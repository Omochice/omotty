//! One felis session mirrored over its own daemon connection.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use anyhow::Context as _;
use felis_client_core::local_socket::resolve_local_socket;
use felis_client_core::{AttachIntent, ImageShadow, Offer, ShadowScreen, connect_or_spawn_daemon};
use felis_protocol::MessageKind;
use felis_protocol::limits::MAX_PASTE_BYTES;
use felis_protocol::messages::{GridMsg, ImageMsg, InputMsg, RequestedDims, SpawnArgs};
use felis_transport::{Delivery, Incoming};
use omotty_core::domain::key_stroke::KeyStroke;
use omotty_core::domain::pane_id::PaneId;
use omotty_core::domain::parked_sessions::{ListedSession, SESSION_TAG, sessions_to_reattach};
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;
use omotty_core::port::terminals::{PasteTooLong, Start};
use tokio::sync::mpsc;

use crate::key_event::{AltKey, key_event};

/// One felis session attached over its own daemon connection.
///
/// The connection runs on a tokio runtime because the felis transport is tokio IO,
/// which the winit event loop cannot drive.
pub struct Session {
    mirror: Mirror,
    input: mpsc::UnboundedSender<InputMsg>,
    runtime: tokio::runtime::Handle,
    id: Arc<OnceLock<u128>>,
}

impl Session {
    /// Creates or attaches a session on the local daemon as `start` says, spawning the daemon when none is listening.
    ///
    /// `events` is woken whenever the screen changes or the connection closes, with each event naming `pane`.
    pub(crate) fn spawn(
        runtime: &tokio::runtime::Handle,
        events: Arc<dyn EventSink>,
        pane: PaneId,
        start: Start,
        rows: u16,
        cols: u16,
    ) -> Self {
        let mirror = Mirror {
            screen: Arc::new(Mutex::new(ShadowScreen::new(rows, cols))),
            images: Arc::new(Mutex::new(ImageShadow::new())),
        };
        let (input_tx, input_rx) = mpsc::unbounded_channel();
        let task_mirror = mirror.clone();
        let id = Arc::new(OnceLock::new());
        let task_id = Arc::clone(&id);
        runtime.spawn(async move {
            let reason = match run(
                task_mirror,
                &task_id,
                input_rx,
                &*events,
                start,
                RequestedDims {
                    rows: u32::from(rows),
                    cols: u32::from(cols),
                    pixel_w: 0,
                    pixel_h: 0,
                },
            )
            .await
            {
                Ok(()) => "daemon closed the connection".to_owned(),
                Err(err) => format!("{err:#}"),
            };
            let _ = events.send(AppEvent::SessionClosed { pane, reason });
        });
        Self {
            mirror,
            input: input_tx,
            runtime: runtime.clone(),
            id,
        }
    }

    /// The daemon's id for the session, once the daemon has created it.
    pub fn id(&self) -> Option<u128> {
        self.id.get().copied()
    }

    /// Locks the shadow screen for reading.
    pub fn shadow(&self) -> MutexGuard<'_, ShadowScreen> {
        lock(&self.mirror.screen)
    }

    /// Locks the Kitty images and their placements for reading.
    pub fn images(&self) -> MutexGuard<'_, ImageShadow> {
        lock(&self.mirror.images)
    }

    /// Has the daemon write the bytes `stroke` stands for into the session's PTY, with `alt` telling what Alt did to it.
    // Encoded by the daemon rather than here, because the bytes depend on modes of the terminal that only the daemon follows in full.
    pub fn send_key(&self, stroke: &KeyStroke, alt: AltKey) {
        if let Some(event) = key_event(stroke, alt) {
            let _ = self.input.send(InputMsg::Key(event));
        }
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

    /// Asks the daemon to resize the session to the given cell grid.
    pub fn resize(&self, rows: u16, cols: u16, pixel_w: u32, pixel_h: u32) {
        lock(&self.mirror.screen).local_resize(rows, cols);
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

/// What a [`Session`] knows of its daemon session, shared between the connection task that writes it and the pane that reads it.
#[derive(Clone)]
struct Mirror {
    screen: Arc<Mutex<ShadowScreen>>,
    images: Arc<Mutex<ImageShadow>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn run(
    mirror: Mirror,
    id: &OnceLock<u128>,
    mut input: mpsc::UnboundedReceiver<InputMsg>,
    events: &dyn EventSink,
    start: Start,
    dims: RequestedDims,
) -> anyhow::Result<()> {
    let socket = resolve_local_socket(None).context("resolve the daemon socket")?;
    // Eager push rather than pull pacing: a paced window must send `NextGridFrame` every vsync,
    // which needs a frame clock this proof of concept does not have yet.
    let mut conn = connect_or_spawn_daemon(&socket, Offer::window(false))
        .await
        .with_context(|| format!("connect to {}", socket.display()))?;
    match start {
        Start::Create { cwd } => {
            let info = conn
                .create_with(SpawnArgs {
                    cwd: cwd
                        .and_then(|dir| dir.into_os_string().into_string().ok())
                        .unwrap_or_default(),
                    dims: Some(dims),
                    tags: vec![SESSION_TAG.to_owned()],
                    ..SpawnArgs::default()
                })
                .await
                .context("create a session")?;
            let _ = id.set(info.id);
        }
        // The session keeps its old size until the pane's first paint sends its own.
        Start::Attach(session) => {
            conn.attach(session, AttachIntent::Deliberate)
                .await
                .with_context(|| format!("attach to the session {session:032x}"))?;
            // Set only once attached, so that a failed attach never makes the closed column destroy a session another client took.
            let _ = id.set(session);
        }
    }

    let mut reader = conn.reader;
    let mut writer = conn.writer;
    let mut driver = conn.driver;

    let writer_task = tokio::spawn(async move {
        while let Some(msg) = input.recv().await {
            if let Err(err) = writer.send(&msg).await {
                return Err(anyhow::Error::from(err).context("write to the daemon"));
            }
        }
        Ok(())
    });

    let result = async {
        while let Some(frame) = reader.next_frame().await? {
            let Incoming::Payload(payload) = driver.classify(&frame)? else {
                continue;
            };
            match payload.kind {
                MessageKind::Grid => {
                    let Delivery::Deliver(delivered) = driver.decode::<GridMsg>(&payload)? else {
                        continue;
                    };
                    lock(&mirror.screen).apply(&delivered.msg)?;
                }
                MessageKind::Image => {
                    let Delivery::Deliver(delivered) = driver.decode::<ImageMsg>(&payload)? else {
                        continue;
                    };
                    lock(&mirror.images).apply(&delivered.msg)?;
                }
                _ => continue,
            }
            if events.send(AppEvent::Redraw).is_err() {
                break;
            }
        }
        anyhow::Ok(())
    }
    .await;
    writer_task.abort();
    result
}
