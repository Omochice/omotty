//! The daemon connection of one session: starting the session over it, mirroring what arrives and writing what is asked for.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use anyhow::Context as _;
use felis_client_core::local_socket::resolve_local_socket;
use felis_client_core::{
    AttachIntent, CarrierConnection, CarrierReader, ConnectError, Connection, ImageShadow, Offer,
    ShadowScreen, connect_or_spawn_daemon,
};
use felis_protocol::MessageKind;
use felis_protocol::messages::{GridMsg, ImageMsg, InputMsg, PushMsg, RequestedDims, SpawnArgs};
use felis_transport::{ClientDriver, Delivery, FrameReader, Incoming};
use omotty_core::domain::parked_sessions::SESSION_TAG;
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;
use omotty_core::port::terminals::{Lost, SessionEnd, Start};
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

/// Creates or attaches the session `start` names and keeps `mirror` up with it until it ends or is lost.
///
/// `id` is set once the daemon has answered for the session, and what arrives on `input` is written to it.
/// Returns nothing once nobody is left to tell.
pub(crate) async fn run(
    mirror: Mirror,
    id: &OnceLock<u128>,
    mut input: mpsc::UnboundedReceiver<InputMsg>,
    events: &dyn EventSink,
    start: Start,
    dims: RequestedDims,
) -> Option<SessionEnd> {
    let conn = match open(id, start, dims).await {
        Ok(conn) => conn,
        Err(NotOpened { reason, may_go_on }) => return Some(lost(&reason, may_go_on)),
    };
    match serve(conn, &mirror, &mut input, events).await {
        Served::Exited => Some(SessionEnd::Exited),
        Served::TakenAway(reason) => Some(SessionEnd::Lost(Lost {
            reason,
            may_go_on: true,
        })),
        Served::Broken(err) => Some(lost(&err, true)),
        Served::Unwatched => None,
    }
}

fn lost(reason: &anyhow::Error, may_go_on: bool) -> SessionEnd {
    SessionEnd::Lost(Lost {
        reason: format!("{reason:#}"),
        may_go_on,
    })
}

/// Why no session came of a [`Start`].
struct NotOpened {
    reason: anyhow::Error,
    /// Whether the daemon may have the session all the same.
    may_go_on: bool,
}

/// Connects to the daemon, spawning it when none is listening, and creates or attaches the session `start` names.
async fn open(
    id: &OnceLock<u128>,
    start: Start,
    dims: RequestedDims,
) -> Result<CarrierConnection, NotOpened> {
    let attaching = matches!(start, Start::Attach(_));
    let unreachable = |reason| NotOpened {
        reason,
        may_go_on: attaching,
    };
    let socket = resolve_local_socket(None)
        .context("resolve the daemon socket")
        .map_err(unreachable)?;
    // Eager push rather than pull pacing: a paced window must send `NextGridFrame` every vsync,
    // which needs a frame clock this proof of concept does not have yet.
    let mut conn = connect_or_spawn_daemon(&socket, Offer::window(false))
        .await
        .with_context(|| format!("connect to {}", socket.display()))
        .map_err(unreachable)?;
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
                .context("create a session")
                .map_err(unreachable)?;
            let _ = id.set(info.id);
        }
        // The session keeps its old size until the pane's first paint sends its own.
        Start::Attach(session) => {
            let attached = conn.attach(session, AttachIntent::Deliberate).await;
            // Not set when the daemon refused, so that the closed column never destroys a session it was refused.
            let refused = matches!(attached, Err(ConnectError::AttachFailed { .. }));
            if !refused {
                let _ = id.set(session);
            }
            attached.map_err(|err| NotOpened {
                may_go_on: !refused,
                reason: anyhow::Error::from(err)
                    .context(format!("attach to the session {session:032x}")),
            })?;
        }
    }
    Ok(conn)
}

/// How the service of one connection came to an end.
enum Served {
    /// The session's shell exited.
    Exited,
    /// The daemon took the session away from this connection, for the reason given, and keeps it.
    TakenAway(String),
    /// The connection failed.
    Broken(anyhow::Error),
    /// The pane or the app is gone.
    Unwatched,
}

/// Mirrors what arrives over `conn` and writes what is asked for on `input`, until either ends.
async fn serve(
    conn: CarrierConnection,
    mirror: &Mirror,
    input: &mut mpsc::UnboundedReceiver<InputMsg>,
    events: &dyn EventSink,
) -> Served {
    let Connection {
        mut reader,
        mut writer,
        mut driver,
        ..
    } = conn;
    let write = async {
        while let Some(msg) = input.recv().await {
            if let Err(err) = writer.send(&msg).await {
                // The daemon says that the shell exited before it closes the connection, so the reader is given time to come across that.
                tokio::time::sleep(LAST_WORDS).await;
                return Served::Broken(anyhow::Error::from(err).context("write to the daemon"));
            }
        }
        Served::Unwatched
    };
    let read = async {
        let read = mirror_frames(&mut reader, &mut driver, mirror, events).await;
        read.unwrap_or_else(Served::Broken)
    };
    tokio::select! {
        served = read => served,
        served = write => served,
    }
}

/// How long a connection that can no longer be written to is still read from.
const LAST_WORDS: Duration = Duration::from_secs(1);

async fn mirror_frames(
    reader: &mut FrameReader<CarrierReader>,
    driver: &mut ClientDriver,
    mirror: &Mirror,
    events: &dyn EventSink,
) -> anyhow::Result<Served> {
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
            MessageKind::Push => {
                let Delivery::Deliver(delivered) = driver.decode::<PushMsg>(&payload)? else {
                    continue;
                };
                match delivered.msg {
                    PushMsg::SessionExited { .. } => return Ok(Served::Exited),
                    PushMsg::Evicted { reason } => return Ok(Served::TakenAway(reason)),
                    PushMsg::Reattach { .. } | PushMsg::RetargetHost { .. } => continue,
                }
            }
            _ => continue,
        }
        if events.send(AppEvent::Redraw).is_err() {
            return Ok(Served::Unwatched);
        }
    }
    anyhow::bail!("the daemon closed the connection")
}
