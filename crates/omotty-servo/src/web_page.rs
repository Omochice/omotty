//! One Servo webview shown in a column, and the delegate through which Servo reports on it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Context as _;
use dpi::{PhysicalPosition, PhysicalSize};
use euclid::default::Vector2D;
use omotty_core::domain::geometry::Point;
use omotty_core::domain::key_stroke::KeyStroke;
use omotty_core::domain::pane_id::PaneId;
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;
use omotty_core::port::pages::{Page, Scroll, Url};
use servo::{
    DeviceVector2D, EmbedderControl, EmbedderControlId, InputEvent, JSValue, LoadStatus,
    MouseButtonAction, MouseButtonEvent, RenderingContext as _, WebView, WebViewDelegate,
    WebViewVector, WheelDelta, WheelEvent, WheelMode,
};

use crate::context::PageContext;
use crate::keys::keyboard_event;
use crate::scripts;

/// How far `j` and `k` scroll, in CSS pixels.
const STEP_CSS_PX: f32 = 60.0;

/// A line is about 76 device pixels in servoshell.
const LINE_HEIGHT_PX: f64 = 76.0;

/// A mouse button the page is told about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// The primary button.
    Left,
    /// The secondary button.
    Right,
    /// The wheel pressed as a button.
    Middle,
}

/// How far a wheel or trackpad asked to scroll, right and down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wheel {
    /// In lines, as a wheel with notches reports.
    Lines(f32, f32),
    /// In device pixels, as a trackpad reports.
    Pixels(f64, f64),
}

/// One Servo webview shown in a column.
pub struct WebPage {
    pane: PaneId,
    events: Arc<dyn EventSink>,
    webview: WebView,
    /// The text input that holds the focus, while one does.
    editing: Rc<Cell<Option<EmbedderControlId>>>,
    /// Whether an element the page made editable holds the focus, as last asked of the page.
    editable_focused: Rc<Cell<bool>>,
    context: Rc<PageContext>,
    /// The texture wgpu reads the page from, and the surface generation it was made from.
    texture: Option<(u64, wgpu::Texture)>,
    frame_ready: Rc<Cell<bool>>,
    title: Rc<RefCell<Option<String>>>,
    size: PhysicalSize<u32>,
    focused: bool,
}

/// What a page shares with the delegate that Servo reports to.
#[derive(Clone)]
pub(crate) struct Shared {
    pub frame_ready: Rc<Cell<bool>>,
    pub title: Rc<RefCell<Option<String>>>,
    pub editing: Rc<Cell<Option<EmbedderControlId>>>,
    pub editable_focused: Rc<Cell<bool>>,
}

impl WebPage {
    pub(crate) fn new(
        pane: PaneId,
        events: Arc<dyn EventSink>,
        webview: WebView,
        context: Rc<PageContext>,
        shared: Shared,
        size: PhysicalSize<u32>,
    ) -> Self {
        Self {
            pane,
            events,
            webview,
            editing: shared.editing,
            editable_focused: shared.editable_focused,
            context,
            texture: None,
            frame_ready: shared.frame_ready,
            title: shared.title,
            size,
            focused: false,
        }
    }

    /// Renders the page into its surface when Servo has a new frame.
    pub fn prepare(&mut self) {
        if !self.frame_ready.replace(false) {
            return;
        }
        match self.context.make_current() {
            Ok(()) => {
                self.webview.paint();
                self.context.present();
            }
            Err(err) => eprintln!("omotty: make the page's GL context current: {err:?}"),
        }
    }

    /// The texture the page is painted into, with the surface generation it reads, once the page can be shown to wgpu.
    ///
    /// The texture is made again only when the surface was replaced, so a caller keeping anything made from it can tell by the generation.
    ///
    /// # Errors
    /// Fails when the surface cannot be read or wgpu cannot wrap it.
    #[cfg(target_os = "macos")]
    pub fn texture(
        &mut self,
        device: &wgpu::Device,
    ) -> anyhow::Result<Option<(u64, &wgpu::Texture)>> {
        let generation = self.context.generation();
        if !self
            .texture
            .as_ref()
            .is_some_and(|(made_from, _)| *made_from == generation)
        {
            let surface = self
                .context
                .io_surface()
                .map_err(|err| anyhow::anyhow!("{err:?}"))
                .context("get the page's IOSurface")?;
            let texture = crate::metal_import::texture_from_io_surface(
                device,
                &surface,
                self.context.size(),
            )?;
            self.texture = Some((generation, texture));
        }
        Ok(self
            .texture
            .as_ref()
            .map(|(generation, texture)| (*generation, texture)))
    }

    /// Always `None`: only Metal can read the surface the page is painted into.
    #[cfg(not(target_os = "macos"))]
    pub fn texture(&mut self, _: &wgpu::Device) -> anyhow::Result<Option<(u64, &wgpu::Texture)>> {
        Ok(None)
    }

    /// Tells the page whether its column holds the focus, which decides whether it shows a caret and takes keys.
    pub fn set_focused(&mut self, focused: bool) {
        if focused != self.focused {
            self.focused = focused;
            self.webview.set_focused(focused);
        }
    }

    /// Resizes the page to `size`, in device pixels; an empty side is widened to one pixel, which Servo accepts.
    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        let size = PhysicalSize::new(size.width.max(1), size.height.max(1));
        if size != self.size {
            self.size = size;
            // The webview resizes its rendering context itself.
            self.webview.resize(size);
        }
    }

    /// Follows the window to a display with another scale factor.
    pub fn set_scale_factor(&self, scale_factor: f64) {
        self.webview
            .set_hidpi_scale_factor(euclid::Scale::new(scale_factor as f32));
    }

    /// The page's size in device pixels.
    pub fn size_px(&self) -> PhysicalSize<u32> {
        self.size
    }

    /// `position` is in device pixels relative to the page's top-left corner.
    pub fn mouse_move(&self, position: PhysicalPosition<f64>) {
        self.webview
            .notify_input_event(InputEvent::MouseMove(servo::MouseMoveEvent::new(point(
                position,
            ))));
    }

    /// `position` is in device pixels relative to the page's top-left corner.
    pub fn mouse_button(&self, pressed: bool, button: Button, position: PhysicalPosition<f64>) {
        let action = if pressed {
            MouseButtonAction::Down
        } else {
            MouseButtonAction::Up
        };
        let button = match button {
            Button::Left => servo::MouseButton::Primary,
            Button::Right => servo::MouseButton::Secondary,
            Button::Middle => servo::MouseButton::Auxiliary,
        };
        self.webview
            .notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(
                action,
                button,
                point(position),
            )));
        if !pressed {
            self.ask_editable_focused();
        }
    }

    /// `position` is in device pixels relative to the page's top-left corner.
    pub fn wheel(&self, delta: Wheel, position: PhysicalPosition<f64>) {
        let (x, y) = match delta {
            Wheel::Lines(x, y) => (f64::from(x) * LINE_HEIGHT_PX, f64::from(y) * LINE_HEIGHT_PX),
            Wheel::Pixels(x, y) => (x, y),
        };
        self.webview
            .notify_input_event(InputEvent::Wheel(WheelEvent::new(
                WheelDelta {
                    x,
                    y,
                    z: 0.0,
                    mode: WheelMode::DeltaPixel,
                },
                point(position),
            )));
    }

    // Asked after whatever may move the focus, because a script can only be asked, not listened to.
    // Asking before each key instead would hold every key back until the page answers.
    fn ask_editable_focused(&self) {
        ask_editable_focused(&self.webview, self.editable_focused.clone());
    }

    /// Runs `script` in the page and hands its value to `done`, redrawing the window afterwards so that whatever `done` keeps is shown.
    fn evaluate(&self, script: impl ToString, done: impl FnOnce(JSValue) + 'static) {
        let events = Arc::clone(&self.events);
        self.webview.evaluate_javascript(script, move |result| {
            match result {
                Ok(value) => done(value),
                Err(err) => eprintln!("omotty: run a script in the page: {err:?}"),
            }
            let _ = events.send(AppEvent::Redraw);
        });
    }
}

impl Page for WebPage {
    fn title(&self) -> Option<String> {
        self.title.borrow().clone()
    }

    fn url(&self) -> Option<Url> {
        self.webview.url()
    }

    fn load(&self, url: Url) {
        self.webview.load(url);
    }

    fn back(&self) {
        self.webview.go_back(1);
    }

    fn forward(&self) {
        self.webview.go_forward(1);
    }

    fn reload(&self) {
        self.webview.reload();
    }

    fn scroll(&self, by: Scroll) {
        let half_page = self.size.height as f32 / 2.0;
        let step = |css_px: f32| {
            servo::Scroll::Delta(WebViewVector::Page(Vector2D::new(0.0, css_px).cast_unit()))
        };
        let half = |device_px: f32| {
            servo::Scroll::Delta(WebViewVector::Device(DeviceVector2D::new(0.0, device_px)))
        };
        let scroll = match by {
            Scroll::StepDown => step(STEP_CSS_PX),
            Scroll::StepUp => step(-STEP_CSS_PX),
            Scroll::HalfPageDown => half(half_page),
            Scroll::HalfPageUp => half(-half_page),
            Scroll::Top => servo::Scroll::Start,
            Scroll::Bottom => servo::Scroll::End,
        };
        let middle = PhysicalPosition::new(
            f64::from(self.size.width) / 2.0,
            f64::from(self.size.height) / 2.0,
        );
        self.webview.notify_scroll_event(scroll, point(middle));
    }

    fn key(&self, stroke: &KeyStroke) {
        self.webview
            .notify_input_event(InputEvent::Keyboard(servo::KeyboardEvent::new(
                keyboard_event(stroke),
            )));
        if stroke.pressed {
            self.ask_editable_focused();
        }
    }

    fn click(&self, at: Point) {
        let position = PhysicalPosition::new(at.x, at.y);
        self.mouse_move(position);
        self.mouse_button(true, Button::Left, position);
        self.mouse_button(false, Button::Left, position);
    }

    fn find_clickables(&self) {
        let pane = self.pane;
        let events = Arc::clone(&self.events);
        // Read now rather than in the callback, which cannot borrow the webview.
        let scale = self.webview.device_pixels_per_css_pixel().get();
        self.webview
            .evaluate_javascript(scripts::CLICKABLE, move |result| match result {
                Ok(value) => {
                    let targets = scripts::clickable_rects(value, scale);
                    let _ = events.send(AppEvent::Clickables { pane, targets });
                }
                Err(err) => eprintln!("omotty: find the clickables of the page: {err:?}"),
            });
    }

    fn find(&self, text: &str) {
        self.evaluate(scripts::find(text), |_| {});
    }

    fn next_match(&self) {
        self.evaluate(scripts::step(1), |_| {});
    }

    fn previous_match(&self) {
        self.evaluate(scripts::step(-1), |_| {});
    }

    fn editing(&self) -> bool {
        self.editing.get().is_some() || self.editable_focused.get()
    }

    fn leave_editing(&self) {
        self.editable_focused.set(false);
        self.evaluate(scripts::BLUR, |_| {});
    }
}

/// Asks the page in `webview` whether an element it made editable holds the focus, and keeps the answer in `answer`.
fn ask_editable_focused(webview: &WebView, answer: Rc<Cell<bool>>) {
    webview.evaluate_javascript(scripts::EDITABLE_FOCUSED, move |result| {
        // A page that cannot answer, such as one still loading, keeps the last answer.
        if let Ok(JSValue::Boolean(focused)) = result {
            answer.set(focused);
        }
    });
}

fn point(position: PhysicalPosition<f64>) -> servo::WebViewPoint {
    servo::DevicePoint::new(position.x as f32, position.y as f32).into()
}

/// What Servo reports about one page, kept where the page reads it.
pub(crate) struct Delegate {
    pub events: Arc<dyn EventSink>,
    pub shared: Shared,
}

impl WebViewDelegate for Delegate {
    // A page can put the focus in an editable element as it loads, before any click or key would ask.
    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        match status {
            // Servo hides no control of a document that is gone, so an input method shown for the old document would otherwise be remembered forever.
            LoadStatus::Started => {
                self.shared.editing.set(None);
                self.shared.editable_focused.set(false);
            }
            LoadStatus::Complete => {
                ask_editable_focused(&webview, self.shared.editable_focused.clone())
            }
            _ => {}
        }
    }

    // Servo asks for an input method when a text input gains the focus, which is how omotty learns that keys belong to the page.
    fn show_embedder_control(&self, _: WebView, control: EmbedderControl) {
        if let EmbedderControl::InputMethod(input) = control {
            self.shared.editing.set(Some(input.id()));
        }
    }

    fn hide_embedder_control(&self, _: WebView, control: EmbedderControlId) {
        if self.shared.editing.get() == Some(control) {
            self.shared.editing.set(None);
        }
    }

    fn notify_new_frame_ready(&self, _: WebView) {
        self.shared.frame_ready.set(true);
        let _ = self.events.send(AppEvent::Redraw);
    }

    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        *self.shared.title.borrow_mut() = title;
        let _ = self.events.send(AppEvent::Redraw);
    }
}
