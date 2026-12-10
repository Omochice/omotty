use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use anyhow::Context as _;
use felis_client_core::local_socket::resolve_local_socket;
use felis_client_core::{Offer, ShadowScreen, connect_or_spawn_daemon};
use felis_protocol::MessageKind;
use felis_protocol::messages::{GridMsg, InputMsg, RequestedDims, SpawnArgs};
use felis_transport::{Delivery, Incoming};
use tokio::sync::mpsc;
use winit::event_loop::EventLoopProxy;

use crate::Wake;
use crate::pane_id::PaneId;

/// What a [`Session`] reports to its consumer.
#[derive(Debug)]
pub enum SessionEvent {
    /// The shadow screen changed and should be redrawn.
    Updated,
    /// The connection to the daemon ended; the payload explains why.
    Closed(String),
}

/// One felis session attached over its own daemon connection.
///
/// The connection runs on a tokio runtime because the felis transport is tokio IO,
/// which the winit event loop cannot drive.
pub struct Session {
    shadow: Arc<Mutex<ShadowScreen>>,
    input: mpsc::UnboundedSender<InputMsg>,
    runtime: tokio::runtime::Handle,
    id: Arc<OnceLock<u128>>,
}

impl Session {
    /// Creates a session on the local daemon, spawning the daemon when none is listening.
    ///
    /// `events` is woken whenever the screen changes or the connection closes, with each event naming `pane`.
    pub fn spawn(
        runtime: &tokio::runtime::Handle,
        events: EventLoopProxy<Wake>,
        pane: PaneId,
        rows: u16,
        cols: u16,
    ) -> Self {
        let shadow = Arc::new(Mutex::new(ShadowScreen::new(rows, cols)));
        let (input_tx, input_rx) = mpsc::unbounded_channel();
        let task_shadow = Arc::clone(&shadow);
        let id = Arc::new(OnceLock::new());
        let task_id = Arc::clone(&id);
        runtime.spawn(async move {
            let reason = match run(task_shadow, &task_id, input_rx, &events, pane, rows, cols).await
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
            shadow,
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
        lock(&self.shadow)
    }

    /// Writes already-encoded bytes into the session's PTY.
    pub fn send_bytes(&self, bytes: Vec<u8>) {
        let _ = self.input.send(InputMsg::KeyBytes(bytes));
    }

    /// Asks the daemon to resize the session to the given cell grid.
    pub fn resize(&self, rows: u16, cols: u16, pixel_w: u32, pixel_h: u32) {
        lock(&self.shadow).local_resize(rows, cols);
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

fn lock(shadow: &Mutex<ShadowScreen>) -> MutexGuard<'_, ShadowScreen> {
    shadow.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn run(
    shadow: Arc<Mutex<ShadowScreen>>,
    id: &OnceLock<u128>,
    mut input: mpsc::UnboundedReceiver<InputMsg>,
    events: &EventLoopProxy<Wake>,
    pane: PaneId,
    rows: u16,
    cols: u16,
) -> anyhow::Result<()> {
    let socket = resolve_local_socket(None).context("resolve the daemon socket")?;
    // Eager push rather than pull pacing: a paced window must send `NextGridFrame` every vsync,
    // which needs a frame clock this proof of concept does not have yet.
    let mut conn = connect_or_spawn_daemon(&socket, Offer::window(false))
        .await
        .with_context(|| format!("connect to {}", socket.display()))?;
    let info = conn
        .create_with(SpawnArgs {
            dims: Some(RequestedDims {
                rows: u32::from(rows),
                cols: u32::from(cols),
                pixel_w: 0,
                pixel_h: 0,
            }),
            ..SpawnArgs::default()
        })
        .await
        .context("create a session")?;
    let _ = id.set(info.id);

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
            if payload.kind != MessageKind::Grid {
                continue;
            }
            let Delivery::Deliver(delivered) = driver.decode::<GridMsg>(&payload)? else {
                continue;
            };
            lock(&shadow).apply(&delivered.msg)?;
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
