use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use anyhow::Context as _;
use felis_client_core::local_socket::resolve_local_socket;
use felis_client_core::{AttachIntent, ImageShadow, Offer, ShadowScreen, connect_or_spawn_daemon};
use felis_protocol::MessageKind;
use felis_protocol::messages::{GridMsg, ImageMsg, InputMsg, RequestedDims, SpawnArgs};
use felis_transport::{Delivery, Incoming};
use omotty_core::domain::parked_sessions::{ListedSession, SESSION_TAG, sessions_to_reattach};
use tokio::sync::mpsc;
use winit::event_loop::EventLoopProxy;

use crate::Wake;
use omotty_core::domain::pane_id::PaneId;

/// What a [`Session`] reports to its consumer.
#[derive(Debug)]
pub enum SessionEvent {
    /// The shadow screen changed and should be redrawn.
    Updated,
    /// The connection to the daemon ended; the payload explains why.
    Closed(String),
}

/// Where a [`Session`] gets its daemon session from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// A new session, tagged as omotty's.
    Create,
    /// The existing session with this id.
    Attach(u128),
}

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
    pub fn spawn(
        runtime: &tokio::runtime::Handle,
        events: EventLoopProxy<Wake>,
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
                &events,
                pane,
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
            let _ = events.send_event(Wake::Terminal {
                pane,
                event: SessionEvent::Closed(reason),
            });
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

    /// Writes already-encoded bytes into the session's PTY.
    pub fn send_bytes(&self, bytes: Vec<u8>) {
        let _ = self.input.send(InputMsg::KeyBytes(bytes));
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
    pub fn destroy(&self) -> Option<tokio::task::JoinHandle<()>> {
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
pub async fn parked_sessions() -> anyhow::Result<Vec<u128>> {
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
    events: &EventLoopProxy<Wake>,
    pane: PaneId,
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
        Start::Create => {
            let info = conn
                .create_with(SpawnArgs {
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
            if events
                .send_event(Wake::Terminal {
                    pane,
                    event: SessionEvent::Updated,
                })
                .is_err()
            {
                break;
            }
        }
        anyhow::Ok(())
    }
    .await;
    writer_task.abort();
    result
}
