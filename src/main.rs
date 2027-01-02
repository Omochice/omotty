//! omotty, a personal terminal that draws felis sessions in a strip of columns with egui on wgpu.

mod cli;
mod default_browser;
mod draft_files;
mod event_loop_sink;
mod input;
mod locality;
mod look;
mod page_directory;
mod private_directory;
mod request;
mod session_environment;
mod settings_file;
mod strip_files;
mod system_clipboard;
mod system_notifier;
mod ui;
mod xdg;

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Context as _;
use omotty_core::app::strip_app::{Flow, KeyFailed, Past, StripApp};
use omotty_core::app::workspace::APP_TITLE;
use omotty_core::domain::axis::Axis;
use omotty_core::domain::settings::Settings;
use omotty_core::domain::strip_keys::Chord;
use omotty_core::port::desktop::Desktop;
use omotty_core::port::event::AppEvent;
use omotty_felis::daemon::Daemon;
use omotty_felis::{cwd_feed, notification_feed, status_feed};
use omotty_servo::{Browser, Theme};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement as _;
use winit::window::{Window, WindowAttributes, WindowId};

use crate::cli::Invocation;
use crate::default_browser::SystemBrowser;
use crate::draft_files::DraftFiles;
use crate::event_loop_sink::EventLoopSink;
use crate::input::chord::{chord, shifted};
use crate::input::key_input::key_stroke;
use crate::request::serve::serve;
use crate::request::sockets::{self, SocketFile};
use crate::strip_files::StripFiles;
use crate::system_clipboard::SystemClipboard;
use crate::system_notifier::SystemNotifier;
use crate::ui::egui_context;
use crate::ui::gpu::Gpu;
use crate::ui::notice;
use crate::ui::picture::Resolution;
use crate::ui::strip_view::{self, StripView, WindowApp};
use crate::ui::terminal::TerminalSpawner;

/// What wakes the winit event loop from another thread.
///
/// Wraps the app's events rather than being them, so that engines run from the binary can wake the loop without their wake-ups crossing into the core.
pub enum UserEvent {
    /// An event for the app's rules.
    App(AppEvent),
    /// A browser engine has work to run on the main thread.
    Servo,
}

fn main() -> anyhow::Result<ExitCode> {
    let done = match cli::parse(std::env::args_os().skip(1)) {
        Some(Invocation::Window) => return open_window().map(|()| ExitCode::SUCCESS),
        Some(Invocation::Help) => {
            print!("{}", cli::USAGE);
            Ok(ExitCode::SUCCESS)
        }
        Some(Invocation::Ask(errand)) => cli::run(errand).map(|()| ExitCode::SUCCESS),
        Some(Invocation::Browse(address)) => cli::browse(&address),
        None => {
            eprint!("{}", cli::USAGE);
            Ok(ExitCode::from(2))
        }
    };
    Ok(done.unwrap_or_else(|err| {
        eprintln!("omotty: {err:#}");
        ExitCode::FAILURE
    }))
}

fn open_window() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("start the tokio runtime")?;
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .context("create the event loop")?;
    let mut app = App {
        events: Arc::new(EventLoopSink(event_loop.create_proxy())),
        runtime,
        running: None,
        failure: None,
    };
    event_loop.run_app(&mut app).context("run the event loop")?;
    match app.failure {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

struct App {
    events: Arc<EventLoopSink>,
    runtime: tokio::runtime::Runtime,
    running: Option<Running>,
    failure: Option<anyhow::Error>,
}

struct Running {
    window: Arc<Window>,
    gpu: Gpu,
    egui: egui::Context,
    egui_input: egui_winit::State,
    app: WindowApp,
    strip: StripView,
    /// How opaque the backgrounds of the window are, from 0 to 1.
    opacity: f32,
    /// Whether Option is Alt wherever it is not needed for typing text.
    option_as_alt: bool,
    modifiers: ModifiersState,
    title: String,
    /// Kept for as long as the window is open, and nothing when programs cannot reach it.
    _socket: Option<SocketFile>,
}

impl App {
    fn start(&self, event_loop: &ActiveEventLoop) -> anyhow::Result<Running> {
        let settings_file::Loaded {
            settings,
            editor,
            window: window_settings,
            mut problems,
        } = settings_file::load();
        let look = look::Look::load(window_settings);
        let settings = Settings {
            font_size: look.font_size().unwrap_or(settings.font_size),
            programs_copy: look.programs_copy(),
            ..settings
        };
        let window = Arc::new(
            event_loop
                .create_window(window_attributes(&look))
                .context("create the window")?,
        );
        let gpu = Gpu::new(window.clone(), look.translucent())?;
        let opacity = look.opacity();
        let lines_per_notch = look.lines_per_notch();
        let option_as_alt = look.option_as_alt();
        let page_theme = if look.dark() {
            Theme::Dark
        } else {
            Theme::Light
        };
        let egui = egui_context::new(look.family());
        let egui_input = egui_winit::State::new(
            egui.clone(),
            egui::ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            None,
            Some(gpu.max_texture_side()),
        );
        let spawner = TerminalSpawner {
            egui: egui.clone(),
            daemon: Daemon::new(
                self.runtime.handle().clone(),
                self.events.clone(),
                session_environment::added(),
            ),
            resolution: Resolution {
                scale_factor: window.scale_factor() as f32,
                max_texture_side: gpu.max_texture_side(),
            },
            look,
        };
        // A daemon that cannot be listed costs only the old sessions, so the app still starts with a new terminal.
        let sessions = spawner
            .daemon
            .sessions()
            .inspect_err(|err| {
                problems.push(format!("the old sessions could not be listed: {err:#}"));
            })
            .ok();
        let sink = Arc::clone(&self.events);
        // Pages without a directory still work, so its absence is no reason to refuse to start.
        let page_directory = page_directory::prepare()
            .inspect_err(|err| problems.push(format!("pages will forget their logins: {err:#}")))
            .ok();
        let mut browser = Browser::new(
            self.events.clone(),
            Arc::new(move || sink.wake_servo()),
            page_directory,
            page_theme,
        );
        // Before the app starts, as it opens the pages of earlier windows at once.
        let size = window.inner_size();
        let axis = settings
            .columns
            .axis(Axis::Horizontal.in_window(size.width, size.height));
        let scale_factor = window.scale_factor();
        browser.set_new_page(strip_view::new_page(size, scale_factor, axis), scale_factor);
        // Written before anything that can keep the window, and so the notice over it, from opening.
        for problem in &problems {
            eprintln!("omotty: {problem}");
        }
        let (mut app, start_problems) = StripApp::start(
            spawner,
            browser,
            SystemClipboard::default(),
            Desktop {
                browser: Box::new(SystemBrowser),
                notifier: Box::new(SystemNotifier),
                editor: Box::new(DraftFiles::new(editor)),
            },
            settings,
            locality::current(),
            Past {
                store: Box::new(StripFiles::new()),
                sessions,
            },
        )?;
        for problem in &start_problems {
            eprintln!("omotty: {problem}");
        }
        // Said before the first frame, as the size a window opens with is not sure to come as an event ahead of it.
        app.window_resized(size.width, size.height);
        // Asked for as well as followed, because `WindowEvent::Focused` tells of changes only.
        app.set_window_focused(window.has_focus());
        for problem in problems.iter().chain(&start_problems) {
            app.notice_mut().tell(problem, Instant::now());
        }
        status_feed::watch(self.runtime.handle(), self.events.clone());
        cwd_feed::watch(self.runtime.handle(), self.events.clone());
        notification_feed::watch(self.runtime.handle(), self.events.clone());
        // The window is of use without it, so its absence is no reason to refuse to start.
        let socket = self
            .listen()
            .inspect_err(|err| {
                let problem = format!("programs cannot open columns: {err:#}");
                eprintln!("omotty: {problem}");
                app.notice_mut().tell(&problem, Instant::now());
            })
            .ok();
        window.request_redraw();
        Ok(Running {
            window,
            gpu,
            egui,
            egui_input,
            app,
            strip: StripView::new(opacity, lines_per_notch),
            opacity,
            option_as_alt,
            modifiers: ModifiersState::default(),
            title: APP_TITLE.to_owned(),
            _socket: socket,
        })
    }

    /// Lets the programs in terminals ask this window for columns.
    fn listen(&self) -> anyhow::Result<SocketFile> {
        let (listener, file) = sockets::listen(&sockets::directory())?;
        serve(self.runtime.handle(), listener, self.events.clone())?;
        Ok(file)
    }

    fn shut_down(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(mut running) = self.running.take() {
            running.app.settle_all_pages();
            // Nobody sees a notice any more.
            if let Err(err) = running.app.keep_columns_at_last() {
                eprintln!("omotty: {err}");
            }
            let daemon = running.app.into_terminals().daemon;
            daemon.wait_for_destroys();
        }
        event_loop.exit();
    }
}

fn window_attributes(look: &look::Look) -> WindowAttributes {
    let attributes = Window::default_attributes()
        .with_title(APP_TITLE)
        .with_transparent(look.translucent())
        .with_blur(look.blurred())
        .with_inner_size(LogicalSize::new(1400.0, 900.0));
    // The title bar stays as a transparent strip rather than going away with `with_decorations(false)`, because the strip is what lets the window be dragged without `with_movable_by_window_background`, which would also move the window on a drag inside a terminal.
    #[cfg(target_os = "macos")]
    let attributes = {
        use winit::platform::macos::WindowAttributesExtMacOS as _;
        attributes
            .with_titlebar_buttons_hidden(true)
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
    };
    attributes
}

/// Has Option be Alt in `window` if `as_alt`, and pick other characters otherwise.
fn set_option_as_alt(window: &Window, as_alt: bool) {
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{OptionAsAlt, WindowExtMacOS as _};
        window.set_option_as_alt(if as_alt {
            OptionAsAlt::Both
        } else {
            OptionAsAlt::None
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, as_alt);
}

/// Whether Alt picks other characters in `window` now, rather than being a modifier alone.
fn alt_composes(window: &Window) -> bool {
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{OptionAsAlt, WindowExtMacOS as _};
        window.option_as_alt() == OptionAsAlt::None
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        false
    }
}

/// The chord that `event` in `window` makes, `key` being the key of it without modifiers.
fn pressed_chord<'a>(
    key: &'a Key,
    event: &'a KeyEvent,
    modifiers: ModifiersState,
    window: &Window,
) -> Option<Chord<'a>> {
    Some(Chord {
        shifted: shifted(&event.logical_key, modifiers, alt_composes(window)),
        ..chord(key, modifiers)?
    })
}

/// Hands a key press or release in `window` to `app`.
///
/// # Errors
/// Fails when the press asks for a column that cannot be opened, or for a copy or paste that is refused.
fn key(
    app: &mut WindowApp,
    window: &Window,
    event: &KeyEvent,
    modifiers: ModifiersState,
) -> Result<Flow, KeyFailed<anyhow::Error, anyhow::Error, arboard::Error>> {
    let stroke = key_stroke(event, modifiers);
    if !stroke.pressed {
        app.key_released(&stroke);
        return Ok(Flow::Continue);
    }
    let key = event.key_without_modifiers();
    app.key(pressed_chord(&key, event, modifiers, window), &stroke)
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_some() {
            return;
        }
        match self.start(event_loop) {
            Ok(running) => self.running = Some(running),
            Err(err) => {
                self.failure = Some(err);
                event_loop.exit();
            }
        }
    }

    // Quitting from the macOS app menu closes the window without `CloseRequested`, so the pending destroy requests are waited on and the cookies of the pages written here as well.
    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.shut_down(event_loop);
    }

    // The loop sleeps until something happens, so it has to be told when a notice is to go away, a held selection to scroll on, a closed column can no longer be brought back, a page has settled or a program waits no longer.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(running) = &mut self.running else {
            return;
        };
        let now = Instant::now();
        let scrolled = running.strip.tick(&mut running.app, now);
        if running.app.notice_mut().keep_up(now) || scrolled {
            running.window.request_redraw();
        }
        running.app.end_closed(now);
        running.app.answer_programs(now);
        running.app.settle_pages(now);
        // Here rather than after each event that changes the columns, because a terminal learns its session and a page its address without one.
        if let Err(err) = running.app.keep_columns() {
            running.tell(&err);
        }
        let wake = [
            running.app.notice().until(),
            running.app.closed_until(),
            running.app.programs_wait_until(),
            running.app.pages_settle_at(),
            running.strip.until(),
        ];
        event_loop.set_control_flow(
            wake.into_iter()
                .flatten()
                .min()
                .map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
        );
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        let Some(running) = &mut self.running else {
            return;
        };
        let event = match event {
            UserEvent::App(AppEvent::ColumnRequested(request)) => {
                let Some(request) = running.app.unless_late(request, Instant::now()) else {
                    return;
                };
                AppEvent::ColumnRequested(request)
            }
            UserEvent::App(event) => event,
            // A page with a new frame asks for its own redraw.
            UserEvent::Servo => {
                running.app.pages().spin();
                return;
            }
        };
        match running.app.handle(event) {
            Flow::Continue => running.window.request_redraw(),
            Flow::Quit => self.shut_down(event_loop),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(running) = &mut self.running else {
            return;
        };
        // As servoshell does, so that input handed to a page is acted on without waiting for Servo to wake the loop.
        running.app.pages().spin();
        // A prompt acts on what was typed into it once it is painted, and a key that is not for it can close it before that or open another in its place.
        if running.app.takes_text()
            && !running.is_for_egui(&event)
            && !running.egui_input.egui_input().events.is_empty()
        {
            running.redraw();
        }
        // Asked of the app, as egui knows only what is typed: it leaves out the text of a key held with Control or Command, but not that of one held with Alt or of the key that opened the prompt.
        if running.is_for_egui(&event) {
            let _ = running.egui_input.on_window_event(&running.window, &event);
        }
        match event {
            WindowEvent::CloseRequested => self.shut_down(event_loop),
            WindowEvent::Resized(size) => {
                running.gpu.resize(size);
                running.fit(size, running.window.scale_factor());
            }
            WindowEvent::Focused(focused) => running.app.set_window_focused(focused),
            WindowEvent::RedrawRequested => running.redraw(),
            WindowEvent::Occluded(false) => running.window.request_redraw(),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                running.fit(running.window.inner_size(), scale_factor);
                strip_view::set_scale_factor(&mut running.app, scale_factor);
            }
            WindowEvent::ModifiersChanged(modifiers) => running.modifiers = modifiers.state(),
            WindowEvent::CursorMoved { position, .. } => {
                if running
                    .strip
                    .pointer_moved(&mut running.app, position, running.modifiers)
                {
                    running.window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                running.strip.mouse_button(
                    &mut running.app,
                    state.is_pressed(),
                    button,
                    running.modifiers,
                );
                running.window.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if running
                    .strip
                    .wheel(&mut running.app, delta, running.modifiers)
                {
                    running.window.request_redraw();
                }
            }
            // Sent once for every file, and without the place it was dropped at.
            // The pointer was last heard of before the drag began, so the focus says better which terminal is meant.
            WindowEvent::DroppedFile(path) => {
                if path
                    .to_str()
                    .is_some_and(|path| running.app.drop_file(path))
                {
                    running.window.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                match key(&mut running.app, &running.window, &event, running.modifiers) {
                    Ok(Flow::Continue) => running.window.request_redraw(),
                    Ok(Flow::Quit) => self.shut_down(event_loop),
                    Err(failed) => running.tell(&failed.to_string()),
                }
            }
            _ => {}
        }
        // Here rather than before the loop sleeps, because the next key can come ahead of that, and winit reads Option when it does.
        if let Some(running) = &mut self.running {
            let as_alt = running.option_as_alt && !running.app.takes_text();
            set_option_as_alt(&running.window, as_alt);
        }
    }
}

impl Running {
    /// Has the columns and the pages fit a window of the inner `size` with `scale_factor`.
    fn fit(&mut self, size: PhysicalSize<u32>, scale_factor: f64) {
        self.app.window_resized(size.width, size.height);
        let new_page = strip_view::new_page(size, scale_factor, self.app.axis());
        self.app.pages_mut().set_new_page(new_page, scale_factor);
        self.window.request_redraw();
    }

    /// Whether egui is to hear of `event`, which it is of all but the key presses that a prompt must not take for typed.
    fn is_for_egui(&self, event: &WindowEvent) -> bool {
        let WindowEvent::KeyboardInput { event, .. } = event else {
            return true;
        };
        let key = event.key_without_modifiers();
        !event.state.is_pressed()
            || self.app.may_be_typed(
                pressed_chord(&key, event, self.modifiers, &self.window),
                &key_stroke(event, self.modifiers),
            )
    }

    /// Shows `what` went wrong over the window, and writes it to stderr, where it stays.
    fn tell(&mut self, what: &str) {
        eprintln!("omotty: {what}");
        self.app.notice_mut().tell(what, Instant::now());
        self.window.request_redraw();
    }

    fn redraw(&mut self) {
        self.strip
            .prepare_pages(&mut self.app, &self.gpu.device, &mut self.gpu.renderer);
        let input = self.egui_input.take_egui_input(&self.window);
        let strip = &mut self.strip;
        let app = &mut self.app;
        let mut output = self.egui.run_ui(input, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    strip.paint(app, ui);
                    if let Some(text) = app.notice().text() {
                        notice::paint_over_window(text, ui);
                    }
                });
        });
        self.egui_input
            .handle_platform_output(&self.window, output.platform_output);
        // egui animates a window fading in over the frames that follow, which only come if the window is asked for them.
        if output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|viewport| viewport.repaint_delay.is_zero())
        {
            self.window.request_redraw();
        }
        self.follow_focused_title();
        let primitives = self.egui.tessellate(output.shapes, output.pixels_per_point);
        // The space between the columns, with the color multiplied by the opacity as egui has all colors.
        let opacity = f64::from(self.opacity);
        let clear = wgpu::Color {
            r: 0.01 * opacity,
            g: 0.01 * opacity,
            b: 0.01 * opacity,
            a: opacity,
        };
        // A hidden window gets no frame; `Occluded(false)` asks for the next one.
        self.gpu.render(
            &primitives,
            &mut output.textures_delta,
            output.pixels_per_point,
            clear,
        );
    }

    fn follow_focused_title(&mut self) {
        let title = self.app.title();
        if title != self.title {
            self.window.set_title(&title);
            self.title = title;
        }
    }
}
