//! omotty, a personal terminal that draws felis sessions in a strip of columns with egui on wgpu.

mod chord;
mod cwd_feed;
mod dashboard;
mod egui_fonts;
mod gpu;
mod image_textures;
mod locality;
mod look;
mod session;
mod status_feed;
mod strip_view;
mod terminal;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use omotty_core::app::workspace::APP_TITLE;
use omotty_core::domain::program_status::StatusEvent;
use omotty_core::domain::working_dir::CwdChange;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::window::{Window, WindowAttributes, WindowId};

use crate::gpu::Gpu;
use crate::session::SessionEvent;
use crate::strip_view::{Flow, StripView};
use crate::terminal::TerminalSpawner;
use omotty_core::domain::pane_id::PaneId;

/// What wakes the winit event loop from another thread.
pub enum Wake {
    /// The felis session of the terminal in column `pane` changed.
    Terminal { pane: PaneId, event: SessionEvent },
    /// The program status of some session changed.
    Status(StatusEvent),
    /// The working directory of some session changed.
    Cwd(CwdChange),
}

fn main() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("start the tokio runtime")?;
    let event_loop = EventLoop::<Wake>::with_user_event()
        .build()
        .context("create the event loop")?;
    let mut app = App {
        proxy: event_loop.create_proxy(),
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
    proxy: EventLoopProxy<Wake>,
    runtime: tokio::runtime::Runtime,
    running: Option<Running>,
    failure: Option<anyhow::Error>,
}

struct Running {
    window: Arc<Window>,
    gpu: Gpu,
    egui: egui::Context,
    egui_input: egui_winit::State,
    strip: StripView,
    modifiers: ModifiersState,
    title: String,
}

impl App {
    fn start(&self, event_loop: &ActiveEventLoop) -> anyhow::Result<Running> {
        let window = Arc::new(
            event_loop
                .create_window(window_attributes())
                .context("create the window")?,
        );
        let gpu = Gpu::new(window.clone())?;
        let egui = egui::Context::default();
        let look = look::Look::load();
        egui.set_fonts(egui_fonts::definitions(look.family()));
        let egui_input = egui_winit::State::new(
            egui.clone(),
            egui::ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            None,
            Some(gpu.max_texture_side()),
        );
        let strip = StripView::with_terminals(
            TerminalSpawner {
                egui: egui.clone(),
                runtime: self.runtime.handle().clone(),
                events: self.proxy.clone(),
                scale_factor: window.scale_factor() as f32,
                max_texture_side: gpu.max_texture_side(),
                look,
            },
            &self.parked_sessions(),
        )?;
        status_feed::watch(self.runtime.handle(), self.proxy.clone());
        cwd_feed::watch(self.runtime.handle(), self.proxy.clone());
        window.request_redraw();
        Ok(Running {
            window,
            gpu,
            egui,
            egui_input,
            strip,
            modifiers: ModifiersState::default(),
            title: APP_TITLE.to_owned(),
        })
    }

    // A daemon that cannot be listed costs only the old sessions, so the app still starts with a new terminal.
    fn parked_sessions(&self) -> Vec<u128> {
        let listing = self.runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(2), session::parked_sessions()).await
        });
        match listing {
            Ok(Ok(parked)) => parked,
            Ok(Err(err)) => {
                eprintln!("omotty: reattach the old sessions: {err:#}");
                Vec::new()
            }
            Err(_) => {
                eprintln!("omotty: reattach the old sessions: the daemon did not answer in time");
                Vec::new()
            }
        }
    }

    fn shut_down(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(running) = self.running.take() {
            join_within(
                &self.runtime,
                running.strip.shut_down(),
                Duration::from_secs(1),
            );
        }
        event_loop.exit();
    }
}

fn window_attributes() -> WindowAttributes {
    let attributes = Window::default_attributes()
        .with_title(APP_TITLE)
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

/// Waits on `runtime` for `tasks` to finish, giving up once `limit` has passed.
fn join_within(
    runtime: &tokio::runtime::Runtime,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    limit: Duration,
) {
    // The timeout is built inside the future, because building it needs the runtime's timer and the caller is outside the runtime.
    runtime.block_on(async move {
        let _ = tokio::time::timeout(limit, async move {
            for task in tasks {
                let _ = task.await;
            }
        })
        .await;
    });
}

impl ApplicationHandler<Wake> for App {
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

    // Quitting from the macOS app menu closes the window without `CloseRequested`, so the pending destroy requests are waited on here as well.
    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.shut_down(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Wake) {
        let Some(running) = &mut self.running else {
            return;
        };
        let flow = match event {
            Wake::Terminal {
                event: SessionEvent::Updated,
                ..
            } => Flow::Continue,
            Wake::Terminal {
                pane,
                event: SessionEvent::Closed(reason),
            } => {
                eprintln!("omotty: felis session closed: {reason}");
                running.strip.session_closed(pane)
            }
            Wake::Status(event) => {
                running.strip.record_status(event);
                Flow::Continue
            }
            Wake::Cwd(change) => {
                running.strip.record_cwd(change);
                Flow::Continue
            }
        };
        match flow {
            Flow::Continue => running.window.request_redraw(),
            Flow::Quit => self.shut_down(event_loop),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(running) = &mut self.running else {
            return;
        };
        let _ = running.egui_input.on_window_event(&running.window, &event);
        match event {
            WindowEvent::CloseRequested => self.shut_down(event_loop),
            WindowEvent::Resized(size) => {
                running.gpu.resize(size);
                running.window.request_redraw();
            }
            WindowEvent::RedrawRequested => running.redraw(),
            WindowEvent::Occluded(false) => running.window.request_redraw(),
            WindowEvent::ScaleFactorChanged { .. } => running.window.request_redraw(),
            WindowEvent::ModifiersChanged(modifiers) => running.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                match running.strip.key(&event, running.modifiers) {
                    Flow::Continue => running.window.request_redraw(),
                    Flow::Quit => self.shut_down(event_loop),
                }
            }
            _ => {}
        }
    }
}

impl Running {
    fn redraw(&mut self) {
        let input = self.egui_input.take_egui_input(&self.window);
        let strip = &mut self.strip;
        let mut output = self.egui.run_ui(input, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| strip.paint(ui));
        });
        self.egui_input
            .handle_platform_output(&self.window, output.platform_output);
        self.follow_focused_title();
        let primitives = self.egui.tessellate(output.shapes, output.pixels_per_point);
        let clear = wgpu::Color {
            r: 0.01,
            g: 0.01,
            b: 0.01,
            a: 1.0,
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
        let title = self.strip.title();
        if title != self.title {
            self.window.set_title(&title);
            self.title = title;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_from_outside_the_runtime_lets_the_tasks_finish() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let task = runtime.spawn(async move {
            done_tx.send(()).unwrap();
        });
        join_within(&runtime, vec![task], Duration::from_secs(1));
        assert!(done_rx.try_recv().is_ok());
    }
}
