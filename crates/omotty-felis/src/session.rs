//! One felis session mirrored over its own daemon connection.

use std::cell::Cell;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use anyhow::Context as _;
use felis_client_core::local_socket::resolve_local_socket;
use felis_client_core::viewport::ViewportIntent;
use felis_client_core::{ImageShadow, Offer, ShadowScreen, connect_or_spawn_daemon};
use felis_protocol::limits::MAX_PASTE_BYTES;
use felis_protocol::messages::{InputMsg, RequestedDims};
use omotty_core::domain::key_stroke::KeyStroke;
use omotty_core::domain::mouse_report::MouseReport;
use omotty_core::domain::pane_id::PaneId;
use omotty_core::domain::parked_sessions::{ListedSession, sessions_to_reattach};
use omotty_core::domain::screen_text::ScreenText;
use omotty_core::domain::scroll::{PromptJump, Scroll};
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;
use omotty_core::port::terminals::{PagerKey, PasteTooLong, Start};
use tokio::sync::mpsc;

use crate::history::History;
use crate::key_event::{AltKey, key_event};
use crate::link::{self, Mirror};
use crate::mouse_event::mouse_event;
use crate::pager_key::pager_key_event;
use crate::viewport;

/// One felis session attached over its own daemon connection.
///
/// The connection runs on a tokio runtime because the felis transport is tokio IO,
/// which the winit event loop cannot drive.
pub struct Session {
    mirror: Mirror,
    input: mpsc::UnboundedSender<InputMsg>,
    runtime: tokio::runtime::Handle,
    id: Arc<OnceLock<u128>>,
    events: Arc<dyn EventSink>,
    pane: PaneId,
    /// The history read last and its text, until it is taken.
    history: Arc<Mutex<Option<(ScreenText, History)>>>,
    /// Where the scrolling asked for so far leads, which the shadow screen shows only once the daemon has answered.
    intent: Cell<ViewportIntent>,
}

impl Session {
    /// Creates or attaches a session on the local daemon as `start` says, spawning the daemon when none is listening.
    ///
    /// A session created starts with the variables in `environment` on top of the environment of this process.
    /// `events` is woken whenever the screen changes, and is told how the session ended with an event naming `pane`.
    pub(crate) fn spawn(
        runtime: &tokio::runtime::Handle,
        events: Arc<dyn EventSink>,
        pane: PaneId,
        start: Start,
        environment: Vec<(String, String)>,
        rows: u16,
        cols: u16,
    ) -> Self {
        let mirror = Mirror::new(rows, cols);
        let (input_tx, input_rx) = mpsc::unbounded_channel();
        let task_mirror = mirror.clone();
        let id = Arc::new(OnceLock::new());
        let task_id = Arc::clone(&id);
        let task_events = Arc::clone(&events);
        runtime.spawn(async move {
            let end = link::run(
                task_mirror,
                &task_id,
                input_rx,
                &*task_events,
                start,
                environment,
                RequestedDims {
                    rows: u32::from(rows),
                    cols: u32::from(cols),
                    pixel_w: 0,
                    pixel_h: 0,
                },
            )
            .await;
            if let Some(end) = end {
                let _ = task_events.send(AppEvent::SessionEnded { pane, end });
            }
        });
        Self {
            mirror,
            input: input_tx,
            runtime: runtime.clone(),
            id,
            events,
            pane,
            history: Arc::default(),
            intent: Cell::default(),
        }
    }

    /// The daemon's id for the session, once the daemon has created it.
    pub fn id(&self) -> Option<u128> {
        self.id.get().copied()
    }

    /// Locks the shadow screen for reading.
    pub fn shadow(&self) -> MutexGuard<'_, ShadowScreen> {
        self.mirror.screen()
    }

    /// Locks the Kitty images and their placements for reading.
    pub fn images(&self) -> MutexGuard<'_, ImageShadow> {
        self.mirror.images()
    }

    /// Has the daemon write the bytes `stroke` stands for into the session's PTY, with `alt` telling what Alt did to it.
    // Encoded by the daemon rather than here, because the bytes depend on modes of the terminal that only the daemon follows in full.
    pub fn send_key(&self, stroke: &KeyStroke, alt: AltKey) {
        if let Some(event) = key_event(stroke, alt) {
            let _ = self.input.send(InputMsg::Key(event));
        }
    }

    /// Has the daemon write the bytes of `key` into the session's PTY, `times` times.
    // Encoded by the daemon for the same reason as the keys the user presses: `less` puts the arrow keys in a mode of their own and knows them by no other bytes.
    pub fn press_pager_key(&self, key: PagerKey, times: u32) {
        for _ in 0..times {
            let _ = self.input.send(InputMsg::Key(pager_key_event(key)));
        }
    }

    /// Tells the session's program what the mouse did, unless it did not ask to hear of that.
    // Encoded by the daemon, which also leaves out what the program did not ask for, as only it knows how much the program wants to hear and in which form.
    pub fn report_mouse(&self, report: MouseReport) {
        let _ = self.input.send(InputMsg::Mouse(mouse_event(report)));
    }

    /// Has the daemon write `text` into the session's PTY, between the markers of a paste when the program asked for them.
    ///
    /// # Errors
    /// Fails when `text` is longer than the daemon takes, as it would end the connection over it.
    pub fn paste(&self, text: String) -> Result<(), PasteTooLong> {
        if text.len() > MAX_PASTE_BYTES {
            return Err(PasteTooLong);
        }
        let _ = self.input.send(InputMsg::Paste(text.into_bytes()));
        Ok(())
    }

    /// Has the daemon show another part of the session's history, or the live screen at its bottom.
    pub fn scroll(&self, scroll: Scroll) {
        let (rows, shown) = {
            let shadow = self.shadow();
            (shadow.screen().rows(), shadow.viewport())
        };
        // Asked for on every key typed, nearly all of which find the terminal at the bottom already.
        if scroll == Scroll::Bottom && self.intent.get().is_live(shown) {
            return;
        }
        self.send_viewport(viewport::request(scroll, rows));
    }

    /// Has the daemon show the history from `lines` further up, or further down when negative.
    pub fn scroll_lines(&self, lines: i32) {
        // A swipe goes on sending long after the bottom is reached.
        if lines < 0 && self.intent.get().is_live(self.shadow().viewport()) {
            return;
        }
        self.send_viewport(InputMsg::ViewportStep { rows: lines });
    }

    /// Has the daemon show another prompt of the shell, as far as the shell reports where they are.
    pub fn jump_to_prompt(&self, jump: PromptJump) {
        self.send_viewport(viewport::prompt_request(jump));
    }

    fn send_viewport(&self, request: InputMsg) {
        let mut intent = self.intent.get();
        intent.note(&request);
        self.intent.set(intent);
        let _ = self.input.send(request);
    }

    /// Reads everything the session showed, announcing it with an event once [`Self::take_history`] has it.
    ///
    /// A history that cannot be read is logged and never announced.
    pub fn read_history(&self) {
        let Some(&session) = self.id.get() else {
            return;
        };
        let cols = self.shadow().screen().cols();
        let (slot, events, pane) = (
            Arc::clone(&self.history),
            Arc::clone(&self.events),
            self.pane,
        );
        self.runtime.spawn(async move {
            match History::read(session, cols).await {
                Ok(history) => {
                    // Read here rather than when it is taken, because laying out thousands of rows would hold up a frame.
                    let text = history.text();
                    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some((text, history));
                    let _ = events.send(AppEvent::HistoryRead { pane });
                }
                Err(err) => eprintln!("omotty: {err:#}"),
            }
        });
    }

    /// The history read last with its text, unless it was taken before.
    pub fn take_history(&self) -> Option<(ScreenText, History)> {
        self.history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Asks the daemon to resize the session to the given cell grid.
    pub fn resize(&self, rows: u16, cols: u16, pixel_w: u32, pixel_h: u32) {
        self.mirror.screen().local_resize(rows, cols);
        let _ = self.input.send(InputMsg::Resize {
            dims: RequestedDims {
                rows: u32::from(rows),
                cols: u32::from(cols),
                pixel_w,
                pixel_h,
            },
        });
    }

    /// Asks the daemon to end the session and its shell.
    ///
    /// Dropping the connection is not enough, because the daemon keeps a detached session alive for a later attach.
    /// A session the daemon has not created yet is left alone.
    /// The returned task is what the caller waits on before the runtime goes away.
    pub(crate) fn destroy(&self) -> Option<tokio::task::JoinHandle<()>> {
        let &id = self.id.get()?;
        Some(self.runtime.spawn(async move {
            let result = async {
                let socket = resolve_local_socket(None).context("resolve the daemon socket")?;
                let mut conn = connect_or_spawn_daemon(&socket, Offer::ops())
                    .await
                    .with_context(|| format!("connect to {}", socket.display()))?;
                conn.destroy_session(format!("{id:032x}"))
                    .await
                    .context("destroy the session")?;
                anyhow::Ok(())
            }
            .await;
            if let Err(err) = result {
                eprintln!("omotty: {err:#}");
            }
        }))
    }
}

/// The ids of the sessions omotty left running in the local daemon when it last quit, oldest first.
///
/// # Errors
/// Fails when the daemon cannot be reached or does not answer.
pub(crate) async fn parked_sessions() -> anyhow::Result<Vec<u128>> {
    let socket = resolve_local_socket(None).context("resolve the daemon socket")?;
    let mut conn = connect_or_spawn_daemon(&socket, Offer::ops())
        .await
        .with_context(|| format!("connect to {}", socket.display()))?;
    let listed = conn
        .list_sessions()
        .await
        .context("list the sessions")?
        .into_iter()
        .map(|info| ListedSession {
            id: info.id,
            sequence: info.sequence.get(),
            tags: info.tags,
            attached: !info.attachments.is_empty(),
            exited: info.exited,
        })
        .collect();
    Ok(sessions_to_reattach(listed))
}
