//! One Servo webview shown in a column, and the delegate through which Servo reports on it.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Context as _;
use dpi::{PhysicalPosition, PhysicalSize};
use euclid::default::Vector2D;
use omotty_core::domain::ad_hosts::is_ad_host;
use omotty_core::domain::geometry::Point;
use omotty_core::domain::key_stroke::KeyStroke;
use omotty_core::domain::pane_id::PaneId;
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;
use omotty_core::port::pages::{ClickablesRequest, FieldOutcome, FieldRequest, Page, Scroll, Url};
use servo::{
    ConsoleLogLevel, CreateNewWebViewRequest, DeviceVector2D, EmbedderControl, EmbedderControlId,
    InputEvent, InputEventId, InputEventResult, JSValue, LoadStatus, MouseButtonAction,
    MouseButtonEvent, RenderingContext as _, WebResourceLoad, WebResourceResponse, WebView,
    WebViewDelegate, WebViewVector, WheelDelta, WheelEvent, WheelMode,
};

use crate::after_input::AfterInput;
use crate::context::PageContext;
use crate::editable_focus::EditableFocus;
use crate::field_names::FieldNames;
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
    shared: Shared,
    context: Rc<PageContext>,
    /// The texture wgpu reads the page from, and the surface generation it was made from.
    texture: Option<(u64, wgpu::Texture)>,
    size: PhysicalSize<u32>,
}

/// What a page shares with the delegate that Servo reports to.
#[derive(Clone, Default)]
pub(crate) struct Shared {
    pub frame_ready: Rc<Cell<bool>>,
    /// How often the page began to load.
    pub loads: Rc<Cell<u64>>,
    pub title: Rc<RefCell<Option<String>>>,
    /// The address the page is on its way to, or was last, once it was sent to one.
    pub sent_to: Rc<RefCell<Option<Url>>>,
    /// The text input that holds the focus, while one does.
    pub editing: Rc<Cell<Option<EmbedderControlId>>>,
    /// Whether an element the page made editable holds the focus, as last asked of the page.
    pub editable_focus: Rc<EditableFocus>,
    /// The clicks and keys on their way to the page, which may move the focus there.
    pub moving_focus: Rc<RefCell<HashSet<InputEventId>>>,
    /// What is to happen to the field that holds the focus, which waits for those clicks and keys.
    pub after_input: Rc<AfterInput<InputEventId, FieldAction>>,
    /// The name of the field that was read last.
    pub field_names: Rc<FieldNames>,
    /// Whether the page has held the focus ever since it was asked for the text of a field.
    pub field_just_read: Rc<Cell<bool>>,
    /// The page this one asks for, until the app opens it; dropping it tells the page that none opened.
    pub requested: Rc<Cell<Option<CreateNewWebViewRequest>>>,
}

impl Shared {
    fn count_load(&self) {
        self.loads.set(self.loads.get() + 1);
    }
}

/// What is to happen to the field of a page that holds the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldAction {
    /// It loses the focus.
    Leave,
    /// Its text is read.
    Read(FieldRequest),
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
            shared,
            context,
            texture: None,
            size,
        }
    }

    /// The page as opened with `url`, which it is on its way to until Servo has an address for it.
    pub(crate) fn opened_with(self, url: Url) -> Self {
        *self.shared.sent_to.borrow_mut() = Some(url);
        self
    }

    /// Hands over the page this one asks for, if it still does.
    pub(crate) fn take_requested(&self) -> Option<CreateNewWebViewRequest> {
        self.shared.requested.take()
    }

    /// Renders the page into its surface when Servo has a new frame.
    pub fn prepare(&mut self) {
        if !self.shared.frame_ready.get() {
            return;
        }
        // The frame stays pending on failure without asking for another redraw, so a lasting failure does not spin the loop.
        match self.context.make_current() {
            Ok(()) => {
                self.shared.frame_ready.set(false);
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
    pub fn set_focused(&self, focused: bool) {
        // Many pages tidy a field up when it loses the focus, as it does to the editor, and that is no change the user made.
        // Only the first loss counts, because the user can come back and type in the field before a later one.
        let tidies = !focused && self.webview.focused() && self.shared.field_just_read.take();
        if tidies {
            self.evaluate(scripts::NOTE_FIELD, |_| {});
        }
        self.webview.set_focused(focused);
        if tidies {
            self.evaluate(scripts::SETTLE_FIELD, |_| {});
        }
    }

    /// Resizes the page to `size`, in device pixels; an empty side is widened to one pixel, which Servo accepts.
    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        let size = PhysicalSize::new(size.width.max(1), size.height.max(1));
        self.size = size;
        // Compared with the context rather than the last request, so a surface that could not be made is tried again.
        if size != self.context.size() {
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
        self.leave_first();
        self.tell(
            InputEvent::MouseButton(MouseButtonEvent::new(action, button, point(position))),
            !pressed,
        );
    }

    /// `position` is in device pixels relative to the page's top-left corner.
    pub fn wheel(&self, delta: Wheel, position: PhysicalPosition<f64>) {
        let (x, y) = match delta {
            Wheel::Lines(x, y) => (f64::from(x) * LINE_HEIGHT_PX, f64::from(y) * LINE_HEIGHT_PX),
            Wheel::Pixels(x, y) => (x, y),
        };
        self.webview
            .notify_input_event(InputEvent::Wheel(WheelEvent {
                delta: WheelDelta {
                    x,
                    y,
                    z: 0.0,
                    mode: WheelMode::DeltaPixel,
                },
                point: point(position),
            }));
    }

    /// Hands `event` to the page and, when it `may_move_focus`, asks where the focus is once the page is done with it.
    // Asking right away would have the page answer first, since Servo holds clicks and keys back until the next frame but no script.
    fn tell(&self, event: InputEvent, may_move_focus: bool) {
        let event = self.webview.notify_input_event(event);
        if may_move_focus {
            self.shared.moving_focus.borrow_mut().insert(event);
            self.shared.after_input.sent(event);
        }
    }

    /// Leaves the field that is still to be left, since what is sent to the page from now on is not meant for it.
    // Holding the new click or key back as well would keep the letter before it, but one that was lost with its document would then keep every later one from the page.
    fn leave_first(&self) {
        if self.shared.after_input.holds(&FieldAction::Leave) {
            for action in self.shared.after_input.forget_events() {
                self.act(action);
            }
        }
    }

    fn act(&self, action: FieldAction) {
        act(&self.webview, self.pane, &self.events, &self.shared, action);
    }

    // Asked after whatever may move the focus, because a script can only be asked, not listened to.
    // Asking before each key instead would hold every key back until the page answers.
    fn ask_editable_focused(&self) {
        ask_editable_focused(&self.webview, self.shared.editable_focus.clone());
    }

    fn evaluate(&self, script: impl ToString, done: impl FnOnce(Option<JSValue>) + 'static) {
        evaluate(&self.webview, &self.events, script, done);
    }
}

impl Page for WebPage {
    fn title(&self) -> Option<String> {
        self.shared.title.borrow().clone()
    }

    fn url(&self) -> Option<Url> {
        self.webview
            .url()
            .or_else(|| self.shared.sent_to.borrow().clone())
    }

    fn waits_for_document(&self) -> bool {
        self.webview.load_status() == LoadStatus::Started
    }

    fn loads(&self) -> u64 {
        self.shared.loads.get()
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
        // Servo tells the delegate of the loads a page begins, but not of this one.
        self.shared.count_load();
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
        // The release of a key goes where its press went, which may have been the field.
        if stroke.pressed {
            self.leave_first();
        }
        self.tell(
            InputEvent::Keyboard(servo::KeyboardEvent::new(keyboard_event(stroke))),
            stroke.pressed,
        );
    }

    fn click(&self, at: Point) {
        let position = PhysicalPosition::new(at.x, at.y);
        self.mouse_move(position);
        self.mouse_button(true, Button::Left, position);
        self.mouse_button(false, Button::Left, position);
    }

    fn find_clickables(&self, request: ClickablesRequest) {
        let pane = self.pane;
        let events = Arc::clone(&self.events);
        // Read now rather than in the callback, which cannot borrow the webview.
        let scale = self.webview.device_pixels_per_css_pixel().get();
        self.evaluate(scripts::CLICKABLE, move |value| {
            let Some(value) = value else {
                return;
            };
            let targets = scripts::clickable_rects(value, scale);
            let _ = events.send(AppEvent::Clickables {
                pane,
                request,
                targets,
            });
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
        // A field that is still to be left takes no more keys.
        !self.shared.after_input.holds(&FieldAction::Leave)
            && (self.shared.editing.get().is_some() || self.shared.editable_focus.held())
    }

    fn leave_editing(&self) {
        if let Some(action) = self.shared.after_input.ask(FieldAction::Leave) {
            self.act(action);
        }
    }

    fn read_field(&self, request: FieldRequest) {
        self.shared.field_just_read.set(true);
        if let Some(action) = self.shared.after_input.ask(FieldAction::Read(request)) {
            self.act(action);
        }
    }

    fn write_field(&self, request: FieldRequest, text: &str, focus: bool) {
        let events = Arc::clone(&self.events);
        let Some(name) = self.shared.field_names.of(request) else {
            let outcome = FieldOutcome::Refused;
            let _ = events.send(AppEvent::FieldWritten { request, outcome });
            return;
        };
        if focus {
            self.evaluate(scripts::NOTE_FIELD, |_| {});
            // Before the text goes in, because the field is told of the focus once more when the page gains it, and may empty itself at that.
            self.set_focused(true);
        }
        self.evaluate(scripts::write_field(&name, text, focus), move |value| {
            let outcome = value.map_or(FieldOutcome::Refused, scripts::field_outcome);
            let _ = events.send(AppEvent::FieldWritten { request, outcome });
        });
        self.ask_editable_focused();
    }
}

/// Runs `script` in the page in `webview` and hands its value to `done`, or nothing when it could not be run, redrawing the window afterwards so that whatever `done` keeps is shown.
fn evaluate(
    webview: &WebView,
    events: &Arc<dyn EventSink>,
    script: impl ToString,
    done: impl FnOnce(Option<JSValue>) + 'static,
) {
    let events = Arc::clone(events);
    webview.evaluate_javascript(script, move |result| {
        if let Err(err) = &result {
            eprintln!("omotty: run a script in the page: {err:?}");
        }
        done(result.ok());
        let _ = events.send(AppEvent::Redraw);
    });
}

/// Does `action` in the page in `webview`, which is that of the column `pane`.
fn act(
    webview: &WebView,
    pane: PaneId,
    events: &Arc<dyn EventSink>,
    shared: &Shared,
    action: FieldAction,
) {
    match action {
        FieldAction::Leave => {
            shared.editing.set(None);
            shared.editable_focus.released();
            evaluate(webview, events, scripts::BLUR, |_| {});
        }
        FieldAction::Read(request) => {
            read_field(webview, pane, events, &shared.field_names, request)
        }
    }
}

/// Asks the page in `webview`, which is that of the column `pane`, for the text of the field that holds the focus.
fn read_field(
    webview: &WebView,
    pane: PaneId,
    events: &Arc<dyn EventSink>,
    names: &FieldNames,
    request: FieldRequest,
) {
    let answers = Arc::clone(events);
    let answer = move |text| {
        let _ = answers.send(AppEvent::FieldRead {
            pane,
            request,
            text,
        });
    };
    let Some(name) = names.make(request) else {
        eprintln!("omotty: read the text of a field: the system gives no random bytes");
        answer(None);
        return;
    };
    evaluate(webview, events, scripts::read_field(&name), move |value| {
        answer(value.and_then(scripts::field_text));
    });
}

/// Asks the page in `webview` whether an element it made editable holds the focus, and has `focus` keep the answer.
fn ask_editable_focused(webview: &WebView, focus: Rc<EditableFocus>) {
    let question = focus.asked();
    webview.evaluate_javascript(scripts::EDITABLE_FOCUSED, move |result| {
        // A page that cannot answer, such as one still loading, keeps the last answer.
        if let Ok(JSValue::Boolean(held)) = result {
            focus.answered(question, held);
        }
    });
}

fn point(position: PhysicalPosition<f64>) -> servo::WebViewPoint {
    servo::DevicePoint::new(position.x as f32, position.y as f32).into()
}

/// What Servo reports about one page, kept where the page reads it.
pub(crate) struct Delegate {
    pub pane: PaneId,
    pub events: Arc<dyn EventSink>,
    pub shared: Shared,
}

impl WebViewDelegate for Delegate {
    // A page can put the focus in an editable element as it loads, before any click or key would ask.
    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        match status {
            // Servo hides no control of a document that is gone, so an input method shown for the old document would otherwise be remembered forever.
            LoadStatus::Started => {
                self.shared.count_load();
                self.shared.editing.set(None);
                self.shared.editable_focus.released();
                for action in self.shared.after_input.forget_events() {
                    act(&webview, self.pane, &self.events, &self.shared, action);
                }
            }
            LoadStatus::Complete => {
                ask_editable_focused(&webview, self.shared.editable_focus.clone())
            }
            _ => {}
        }
    }

    fn notify_input_event_handled(&self, page: WebView, event: InputEventId, _: InputEventResult) {
        for action in self.shared.after_input.handled(event) {
            act(&page, self.pane, &self.events, &self.shared, action);
        }
        // Asked last, as the field may just have been left.
        if self.shared.moving_focus.borrow_mut().remove(&event) {
            ask_editable_focused(&page, self.shared.editable_focus.clone());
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

    // Kept for the app to take rather than answered here, because whether and where a column opens is for the app to decide.
    // Servo waits for the answer before it does anything else, so there is never a second request to keep.
    fn request_create_new(&self, _: WebView, request: CreateNewWebViewRequest) {
        self.shared.requested.set(Some(request));
        let opener = self.pane;
        if self
            .events
            .send(AppEvent::PageRequested { opener })
            .is_err()
        {
            // Nobody is left to answer, and Servo could not even shut down while it waits.
            self.shared.requested.take();
        }
    }

    fn notify_closed(&self, _: WebView) {
        let _ = self.events.send(AppEvent::PageClosed { pane: self.pane });
    }

    fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
        let request = &load.request;
        // Servo has no address for a page before the server has answered, and does not name one when another page opens it.
        // Where the server sends it on to is left out, since that may be good for once only.
        if request.is_for_main_frame && !request.is_redirect {
            *self.shared.sent_to.borrow_mut() = Some(request.url.as_url().clone());
        }
        // The top-level document is loaded whatever its host, because opening its address or following a link to it is asking for it.
        if request.is_for_main_frame || !request.url.host_str().is_some_and(is_ad_host) {
            return;
        }
        let url = request.url.as_url().clone();
        // Named by the Fetch standard's strings, because Servo does not export the type of a destination.
        let is_frame = matches!(request.destination.as_str(), "iframe" | "frame");
        let refused = load.intercept(WebResourceResponse::new(url));
        if is_frame {
            // Answered with an empty document rather than cancelled, because Servo waits for another load after a cancelled document and the page around the frame would never finish loading.
            refused.finish();
        } else {
            // Cancelled rather than answered with an empty body, which a page would take for a load that worked.
            refused.cancel();
        }
    }

    fn show_console_message(&self, _: WebView, level: ConsoleLogLevel, message: String) {
        if let Some(report) = console_report(&level, &message) {
            eprintln!("{report}");
        }
    }

    fn notify_crashed(&self, _: WebView, reason: String, backtrace: Option<String>) {
        eprintln!("omotty: a page crashed: {reason}");
        if let Some(backtrace) = backtrace {
            eprintln!("{backtrace}");
        }
    }
}

/// The line to print for what a page wrote to its console, or nothing for a level below an error.
fn console_report(level: &ConsoleLogLevel, message: &str) -> Option<String> {
    // A page writes the levels below an error while it works as intended.
    // Printing them too would bury the one line that says why a page broke.
    matches!(level, ConsoleLogLevel::Error)
        .then(|| format!("omotty: a page logged an error: {message}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_a_page_logs_is_reported() {
        assert_eq!(
            console_report(&ConsoleLogLevel::Error, "x is undefined").as_deref(),
            Some("omotty: a page logged an error: x is undefined")
        );
    }

    #[test]
    fn what_a_page_logs_below_an_error_is_not_reported() {
        for level in [
            ConsoleLogLevel::Log,
            ConsoleLogLevel::Debug,
            ConsoleLogLevel::Info,
            ConsoleLogLevel::Warn,
            ConsoleLogLevel::Trace,
            ConsoleLogLevel::Dir,
            ConsoleLogLevel::Table,
        ] {
            assert_eq!(console_report(&level, "ready"), None, "{level:?}");
        }
    }
}
