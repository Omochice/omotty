//! The daemon connection of one session: starting the session over it, mirroring what arrives and writing what is asked for.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use anyhow::Context as _;
use felis_client_core::local_socket::resolve_local_socket;
use felis_client_core::{AttachIntent, ImageShadow, Offer, ShadowScreen, connect_or_spawn_daemon};
use felis_protocol::MessageKind;
use felis_protocol::messages::{GridMsg, ImageMsg, InputMsg, RequestedDims, SpawnArgs};
use felis_transport::{Delivery, Incoming};
use omotty_core::domain::parked_sessions::SESSION_TAG;
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;
use omotty_core::port::terminals::Start;
use tokio::sync::mpsc;

/// What a [`Session`] knows of its daemon session, shared between the connection task that writes it and the pane that reads it.
#[derive(Clone)]
pub(crate) struct Mirror {
    screen: Arc<Mutex<ShadowScreen>>,
    images: Arc<Mutex<ImageShadow>>,
}

impl Mirror {
    /// A mirror of an empty screen of `rows` by `cols` cells.
    pub(crate) fn new(rows: u16, cols: u16) -> Self {
        Self {
            screen: Arc::new(Mutex::new(ShadowScreen::new(rows, cols))),
            images: Arc::new(Mutex::new(ImageShadow::new())),
        }
    }

    /// Locks the shadow screen.
    pub(crate) fn screen(&self) -> MutexGuard<'_, ShadowScreen> {
        lock(&self.screen)
    }

    /// Locks the Kitty images and their placements.
    pub(crate) fn images(&self) -> MutexGuard<'_, ImageShadow> {
        lock(&self.images)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Creates or attaches the session `start` names and keeps `mirror` up with it until its connection ends.
///
/// `id` is set once the daemon has answered for the session, and what arrives on `input` is written to it.
pub(crate) async fn run(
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
                    mirror.screen().apply(&delivered.msg)?;
                }
                MessageKind::Image => {
                    let Delivery::Deliver(delivered) = driver.decode::<ImageMsg>(&payload)? else {
                        continue;
                    };
                    mirror.images().apply(&delivered.msg)?;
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
