//! Shows an `IOSurface` to wgpu as a texture, which only the Metal backend can do.

use anyhow::Context as _;
use dpi::PhysicalSize;
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{
    MTLDevice as _, MTLPixelFormat, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};

/// The format surfman's surfaces are allocated in.
///
/// Not the sRGB variant: egui-wgpu keeps its own textures as `Rgba8Unorm` and blends in gamma space,
/// so decoding Servo's sRGB values to linear here would darken the page.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// A texture that reads `surface` directly; `size` is the surface's, in pixels.
///
/// # Errors
///
/// Fails when wgpu is not on Metal or Metal refuses the surface.
pub fn texture_from_io_surface(
    device: &wgpu::Device,
    surface: &IOSurfaceRef,
    size: PhysicalSize<u32>,
) -> anyhow::Result<wgpu::Texture> {
    // SAFETY: the device is only used to create a texture here.
    let hal_device = unsafe { device.as_hal::<wgpu::hal::api::Metal>() }
        .context("wgpu is not running on Metal")?;
    let descriptor = MTLTextureDescriptor::new();
    // SAFETY: plain setters on a descriptor this function owns.
    unsafe {
        descriptor.setTextureType(MTLTextureType::Type2D);
        descriptor.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        descriptor.setWidth(size.width as usize);
        descriptor.setHeight(size.height as usize);
        descriptor.setUsage(MTLTextureUsage::ShaderRead);
    }
    let raw = hal_device
        .raw_device()
        .newTextureWithDescriptor_iosurface_plane(&descriptor, surface, 0)
        .context("create a Metal texture over the IOSurface")?;
    drop(hal_device);
    // SAFETY: `raw` is a 2D texture of this format and size, made on wgpu's own Metal device.
    let hal_texture = unsafe {
        wgpu::hal::metal::Device::texture_from_raw(
            raw,
            FORMAT,
            MTLTextureType::Type2D,
            1,
            1,
            wgpu::hal::CopyExtent {
                width: size.width,
                height: size.height,
                depth: 1,
            },
            None,
        )
    };
    // SAFETY: the descriptor matches `hal_texture`; Servo has already drawn into it, so no clear is wanted.
    let texture = unsafe {
        device.create_texture_from_hal::<wgpu::hal::api::Metal>(
            hal_texture,
            &wgpu::TextureDescriptor {
                label: Some("servo page"),
                size: wgpu::Extent3d {
                    width: size.width,
                    height: size.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::TextureUses::UNINITIALIZED,
        )
    };
    Ok(texture)
}
