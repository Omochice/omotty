//! A Servo rendering context whose framebuffer is an `IOSurface`, so the page reaches wgpu without passing through the CPU.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use dpi::PhysicalSize;
use euclid::default::Size2D;
use glow::HasContext as _;
use servo::RenderingContext;
use surfman::{
    Connection, Context, ContextAttributeFlags, ContextAttributes, Device, Error, GLApi, GLVersion,
    Surface, SurfaceAccess, SurfaceType,
};

/// An offscreen OpenGL context, of its own, that Servo paints a page into.
pub struct PageContext {
    gleam: Rc<dyn gleam::gl::Gl>,
    glow: Arc<glow::Context>,
    device: RefCell<Device>,
    context: RefCell<Context>,
    size: Cell<PhysicalSize<u32>>,
    /// Grows each time the surface is replaced, so whoever holds the old one knows to fetch it again.
    generation: Cell<u64>,
}

impl PageContext {
    /// `size` is in device pixels and must not be empty.
    ///
    /// # Errors
    ///
    /// Fails when no OpenGL context or surface of that size can be made.
    pub fn new(size: PhysicalSize<u32>) -> anyhow::Result<Self> {
        Self::create(size).map_err(surfman_error)
    }

    fn create(size: PhysicalSize<u32>) -> Result<Self, Error> {
        let connection = Connection::new()?;
        let adapter = connection.create_adapter()?;
        let device = connection.create_device(&adapter)?;
        let flags = ContextAttributeFlags::ALPHA
            | ContextAttributeFlags::DEPTH
            | ContextAttributeFlags::STENCIL;
        // The versions Servo's own contexts ask for.
        let version = match connection.gl_api() {
            GLApi::GLES => GLVersion { major: 3, minor: 0 },
            GLApi::GL => GLVersion { major: 3, minor: 2 },
        };
        let descriptor = device.create_context_descriptor(&ContextAttributes { flags, version })?;
        let mut context = device.create_context(&descriptor, None)?;
        let ready = (|| {
            let surface = new_surface(&device, &context, size)?;
            bind(&device, &mut context, surface)?;
            device.make_context_current(&context)
        })();
        if let Err(err) = ready {
            // surfman panics when a context is dropped without being destroyed, so `?` would crash instead of returning the error.
            let _ = device.destroy_context(&mut context);
            return Err(err);
        }
        // SAFETY: the context the functions belong to is current on this thread.
        let gleam = unsafe {
            match connection.gl_api() {
                GLApi::GL => {
                    gleam::gl::GlFns::load_with(|name| device.get_proc_address(&context, name))
                }
                GLApi::GLES => {
                    gleam::gl::GlesFns::load_with(|name| device.get_proc_address(&context, name))
                }
            }
        };
        // SAFETY: as above.
        let glow = unsafe {
            glow::Context::from_loader_function(|name| device.get_proc_address(&context, name))
        };
        Ok(Self {
            gleam,
            glow: Arc::new(glow),
            device: RefCell::new(device),
            context: RefCell::new(context),
            size: Cell::new(size),
            generation: Cell::new(0),
        })
    }

    /// Changes whenever [`Self::io_surface`] would return another surface.
    pub fn generation(&self) -> u64 {
        self.generation.get()
    }

    /// The `IOSurface` the page is painted into.
    ///
    /// # Errors
    ///
    /// Fails when the surface cannot be detached from the context and put back.
    #[cfg(target_os = "macos")]
    pub fn io_surface(
        &self,
    ) -> anyhow::Result<objc2_core_foundation::CFRetained<objc2_io_surface::IOSurfaceRef>> {
        self.native_surface().map_err(surfman_error)
    }

    #[cfg(target_os = "macos")]
    fn native_surface(
        &self,
    ) -> Result<objc2_core_foundation::CFRetained<objc2_io_surface::IOSurfaceRef>, Error> {
        let device = self.device.borrow();
        let mut context = self.context.borrow_mut();
        // surfman only hands out the native surface of a surface no context holds.
        let surface = device
            .unbind_surface_from_context(&mut context)?
            .ok_or(Error::Failed)?;
        let native = device.native_surface(&surface).0;
        bind(&device, &mut context, surface)?;
        Ok(native)
    }
}

impl Drop for PageContext {
    fn drop(&mut self) {
        let device = self.device.get_mut();
        let context = self.context.get_mut();
        if let Ok(Some(mut surface)) = device.unbind_surface_from_context(context) {
            let _ = device.destroy_surface(context, &mut surface);
        }
        let _ = device.destroy_context(context);
    }
}

impl RenderingContext for PageContext {
    fn prepare_for_rendering(&self) {
        let device = self.device.borrow();
        let context = self.context.borrow();
        let framebuffer = device
            .context_surface_info(&context)
            .ok()
            .flatten()
            .and_then(|info| info.framebuffer_object);
        // SAFETY: the framebuffer belongs to this context, which Servo has made current.
        unsafe { self.glow.bind_framebuffer(glow::FRAMEBUFFER, framebuffer) };
    }

    /// Always `None`: only screenshots read the page back, and omotty takes none.
    fn read_to_image(&self, _: servo::DeviceIntRect) -> Option<servo::RgbaImage> {
        None
    }

    fn size(&self) -> PhysicalSize<u32> {
        self.size.get()
    }

    fn resize(&self, size: PhysicalSize<u32>) {
        if size == self.size.get() || size.width == 0 || size.height == 0 {
            return;
        }
        let device = self.device.borrow();
        let mut context = self.context.borrow_mut();
        // The replacement is made before the old surface goes, so a failure leaves the page a surface to paint into.
        let replaced = (|| {
            let mut surface = new_surface(&device, &context, size)?;
            let old = match device.unbind_surface_from_context(&mut context) {
                Ok(old) => old,
                Err(err) => {
                    let _ = device.destroy_surface(&mut context, &mut surface);
                    return Err(err);
                }
            };
            if let Err(err) = bind(&device, &mut context, surface) {
                if let Some(old) = old {
                    let _ = bind(&device, &mut context, old);
                }
                return Err(err);
            }
            if let Some(mut old) = old {
                // The replacement is already bound, so failing to free the old one must not undo the resize.
                let _ = device.destroy_surface(&mut context, &mut old);
            }
            Ok(())
        })();
        match replaced {
            Ok(()) => {
                self.size.set(size);
                self.generation.set(self.generation.get() + 1);
            }
            Err(err) => eprintln!("omotty: resize the page surface to {size:?}: {err:?}"),
        }
    }

    /// Flushes instead of swapping: the single surface is read by Metal, which only sees submitted commands.
    fn present(&self) {
        // SAFETY: Servo calls this with the context current.
        unsafe { self.glow.flush() };
    }

    fn make_current(&self) -> Result<(), Error> {
        self.device
            .borrow()
            .make_context_current(&self.context.borrow())
    }

    fn gleam_gl_api(&self) -> Rc<dyn gleam::gl::Gl> {
        self.gleam.clone()
    }

    fn glow_gl_api(&self) -> Arc<glow::Context> {
        self.glow.clone()
    }

    fn connection(&self) -> Option<Connection> {
        Some(self.device.borrow().connection())
    }
}

// surfman's Error implements Debug but not std::error::Error, so neither `?` nor anyhow's Context can take it as it is.
fn surfman_error(err: Error) -> anyhow::Error {
    anyhow::anyhow!("{err:?}")
}

fn new_surface(
    device: &Device,
    context: &Context,
    size: PhysicalSize<u32>,
) -> Result<Surface, Error> {
    let size = Size2D::new(
        i32::try_from(size.width).map_err(|_| Error::Failed)?,
        i32::try_from(size.height).map_err(|_| Error::Failed)?,
    );
    device.create_surface(
        context,
        SurfaceAccess::GPUOnly,
        SurfaceType::Generic { size },
    )
}

fn bind(device: &Device, context: &mut Context, surface: Surface) -> Result<(), Error> {
    device
        .bind_surface_to_context(context, surface)
        .map_err(|(err, mut surface)| {
            let _ = device.destroy_surface(context, &mut surface);
            err
        })
}
