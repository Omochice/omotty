//! The daemon connection of one session: starting the session over it, mirroring what arrives and writing what is asked for.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::Context as _;
use felis_client_core::env_base;
use felis_client_core::local_socket::resolve_local_socket;
use felis_client_core::{
    AttachIntent, Carrier, CarrierConnection, ConnectError, Connection, DialError, ImageShadow,
    Offer, ReconnectError, Reconnector, ShadowScreen,
};
use felis_protocol::MessageKind;
use felis_protocol::messages::{
    AttachFailure, ClipboardSelection, ClipboardWrite, ExitStatus, GridDims, GridMsg, ImageMsg,
    InputMsg, PushMsg, RequestedDims, SpawnArgs,
};
use felis_transport::{ClientDriver, Delivery, FrameReader, Incoming, TransportError};
use omotty_core::domain::pane_id::PaneId;
use omotty_core::domain::parked_sessions::SESSION_TAG;
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;
use omotty_core::port::terminals::{Command, Lost, SessionEnd, Start};
use tokio::io::AsyncRead;
use tokio::sync::{SetOnce, mpsc};
use tokio::time::Instant;

use crate::dial::Dial;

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

    /// Gets ready for a new connection, which sends everything the session shows on a screen of `dims`.
    // The text is left for the first of that to replace, because the connection may break before it comes, and the last screen is then all there is left to read.
    fn expect_screen(&self, dims: GridDims) {
        self.screen().announce_dims(dims.rows, dims.cols);
        *self.images() = ImageShadow::new();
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

/// Who a session is shown to, and hears of what it does.
#[derive(Clone, Copy)]
pub(crate) struct Watcher<'a> {
    /// The pane that shows the session.
    pub(crate) pane: PaneId,
    /// Where the app takes its events.
    pub(crate) events: &'a dyn EventSink,
}

/// Creates or attaches the session `start` names and keeps `mirror` up with it until it ends or is lost.
///
/// A connection that breaks is made again, and only when that fails is the session lost.
///
/// A session created starts with the variables in `environment` on top of the environment of this process.
/// `id` is set once the daemon has answered for the session, and what arrives on `input` is written to it.
/// Returns nothing once nobody is left to tell.
pub(crate) async fn run(
    mirror: Mirror,
    id: &SetOnce<u128>,
    input: mpsc::UnboundedReceiver<InputMsg>,
    watcher: Watcher<'_>,
    start: Start,
    environment: Vec<(String, String)>,
    dims: RequestedDims,
) -> Option<SessionEnd> {
    let mut outbox = Outbox::new(input);
    let mut opened = match open(id, start, environment, dims).await {
        Ok(opened) => opened,
        Err(NotOpened { reason, may_go_on }) => return Some(lost(&reason, may_go_on)),
    };
    let mut quick_breaks = 0;
    loop {
        let served_since = Instant::now();
        // At the size the daemon has the session in rather than the one the pane asked for, as that is what the daemon goes on sending until it has heard of the other.
        mirror.expect_screen(opened.dims);
        let broken = match serve(opened, &mirror, &mut outbox, watcher).await {
            Served::Exited { failed } => return Some(SessionEnd::Exited { failed }),
            Served::TakenAway(reason) => {
                return Some(SessionEnd::Lost(Lost {
                    reason,
                    may_go_on: true,
                }));
            }
            Served::Broken(err) => err,
            Served::Unwatched => return None,
        };
        quick_breaks = if served_since.elapsed() < QUICK_BREAK {
            quick_breaks + 1
        } else {
            0
        };
        // A daemon that answers every new connection and then breaks it, such as over a frame this build cannot read, would otherwise be dialled for ever.
        let Some(&session) = id.get().filter(|_| quick_breaks < MAX_QUICK_BREAKS) else {
            return Some(lost(&broken, true));
        };
        opened = match redial(session).await {
            Ok(opened) => opened,
            Err(end) => return Some(end),
        };
        outbox.start_over();
    }
}

/// A connection to the daemon attached to a session.
struct Opened {
    conn: CarrierConnection,
    /// The size the daemon has the session in.
    dims: GridDims,
    /// Whether the session's shell exited before the connection was made.
    // The daemon does not say so again to a connection that asked for the session all the same.
    exited: bool,
}

/// A connection that broke this soon after it was made counts against making another.
const QUICK_BREAK: Duration = Duration::from_secs(5);

/// How many connections in a row may break quickly before the session counts as lost.
const MAX_QUICK_BREAKS: u32 = 3;

/// Attaches to `session` again, trying for a while as the daemon may be in the middle of replacing itself.
async fn redial(session: u128) -> Result<Opened, SessionEnd> {
    let socket = resolve_local_socket(None)
        .context("resolve the daemon socket")
        .map_err(|err| lost(&err, true))?;
    let reconnector = Reconnector {
        carrier: Carrier::Local(socket.into()),
        offer: Offer::window(false),
    };
    match reconnector.redial(session).await {
        Ok(landed) => Ok(Opened {
            conn: landed.conn,
            dims: landed.attach.dims,
            exited: landed.attach.exited,
        }),
        Err(ReconnectError::SessionGone(err)) if shell_exited(&err) => {
            Err(SessionEnd::Exited { failed: false })
        }
        Err(ReconnectError::SessionGone(err)) => Err(lost(&err.into(), false)),
        Err(err) => Err(lost(&err.into(), true)),
    }
}

fn shell_exited(err: &DialError) -> bool {
    matches!(
        err,
        DialError::Attach {
            source: ConnectError::AttachFailed {
                reason: AttachFailure::SessionExited | AttachFailure::SessionEnding,
                ..
            },
            ..
        }
    )
}

/// What the pane wants written to the daemon.
struct Outbox {
    input: mpsc::UnboundedReceiver<InputMsg>,
    /// The size the pane asked for last, or `None` for one that was never in view.
    // The size the session started with does not count, as it is no more than a guess, and one attached to has a size of its own.
    size: Option<RequestedDims>,
    /// Whether the size is to be told before anything else, to a connection that has not heard of it.
    size_untold: bool,
}

impl Outbox {
    /// What arrives on `input`.
    fn new(input: mpsc::UnboundedReceiver<InputMsg>) -> Self {
        Self {
            input,
            size: None,
            size_untold: false,
        }
    }

    /// The next message to write, or `None` once the pane is gone.
    async fn next(&mut self) -> Option<InputMsg> {
        if std::mem::take(&mut self.size_untold)
            && let Some(dims) = self.size
        {
            return Some(InputMsg::Resize { dims });
        }
        let msg = self.input.recv().await?;
        self.note(&msg);
        Some(msg)
    }

    /// Gets ready for a new connection, which is to be told the size first if there is one to tell.
    ///
    /// Whatever else was asked for while there was no connection is dropped.
    // Dropped rather than written late, as keys pressed at a screen that did not answer would act on whatever is there by then.
    fn start_over(&mut self) {
        while let Ok(msg) = self.input.try_recv() {
            self.note(&msg);
        }
        self.size_untold = true;
    }

    fn note(&mut self, msg: &InputMsg) {
        if let InputMsg::Resize { dims } = msg {
            self.size = Some(*dims);
        }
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
    id: &SetOnce<u128>,
    start: Start,
    environment: Vec<(String, String)>,
    dims: RequestedDims,
) -> Result<Opened, NotOpened> {
    let attaching = matches!(start, Start::Attach(_));
    let unreachable = |reason| NotOpened {
        reason,
        may_go_on: attaching,
    };
    // Eager push rather than pull pacing: a paced window must send `NextGridFrame` every vsync, which needs a frame clock the app does not have.
    let mut conn = Dial::OrSpawn
        .connect(Offer::window(false))
        .await
        .map_err(unreachable)?;
    let args = match start {
        Start::Create { cwd } => spawn_args(cwd, None, dims),
        Start::Run { cwd, command } => spawn_args(Some(cwd), Some(command), dims),
        // The session keeps its old size until the pane's first paint sends its own.
        Start::Attach(session) => {
            let attached = conn.attach(session, AttachIntent::Deliberate).await;
            // Not set when the daemon refused, so that the closed column never destroys a session it was refused.
            let refused = matches!(attached, Err(ConnectError::AttachFailed { .. }));
            if !refused {
                let _ = id.set(session);
            }
            let info = attached.map_err(|err| NotOpened {
                may_go_on: !refused,
                reason: anyhow::Error::from(err)
                    .context(format!("attach to the session {session:032x}")),
            })?;
            return Ok(Opened {
                conn,
                dims: info.dims,
                exited: info.exited,
            });
        }
    };
    let info = conn
        .create_with(SpawnArgs {
            env: environment,
            ..args
        })
        .await
        .context("create a session")
        .map_err(unreachable)?;
    let _ = id.set(info.id);
    Ok(Opened {
        conn,
        dims: info.dims,
        // One whose program is over this soon is told of like any other.
        exited: false,
    })
}

/// A session of omotty's that runs `command`, or a shell when there is none, in `cwd` on a screen of `dims`.
fn spawn_args(cwd: Option<PathBuf>, command: Option<Command>, dims: RequestedDims) -> SpawnArgs {
    // The daemon starts the user's shell for a command without a name.
    let (command, args) = command
        .map(|command| (command.program, command.args))
        .unwrap_or_default();
    let cwd = cwd.and_then(|dir| dir.into_os_string().into_string().ok());
    SpawnArgs {
        command,
        args,
        env_base: env_base::capture().map(|variables| moved_to(variables, cwd.as_deref())),
        cwd: cwd.unwrap_or_default(),
        dims: Some(dims),
        tags: vec![SESSION_TAG.to_owned()],
        ..SpawnArgs::default()
    }
}

/// The environment `variables` of this process as a program that starts in `cwd` is to have them.
// A shell would put this right by itself, but the daemon starts a command without one, and a makefile that says `$(PWD)` takes the variable at its word.
fn moved_to(mut variables: Vec<(Vec<u8>, Vec<u8>)>, cwd: Option<&str>) -> Vec<(Vec<u8>, Vec<u8>)> {
    variables.retain(|(name, _)| name != b"PWD" && name != b"OLDPWD");
    variables.extend(cwd.map(|cwd| (b"PWD".to_vec(), cwd.into())));
    variables
}

/// Whether a program that ended with `status` says that it failed, which one the daemon knows no status of does not.
fn is_failure(status: Option<ExitStatus>) -> bool {
    status.is_some_and(|status| status != ExitStatus::Code(0))
}

/// How the service of one connection came to an end.
enum Served {
    /// The session's shell exited, saying that it failed or not.
    Exited { failed: bool },
    /// The daemon took the session away from this connection, for the reason given, and keeps it.
    TakenAway(String),
    /// The connection failed.
    Broken(anyhow::Error),
    /// The pane or the app is gone.
    Unwatched,
}

/// Mirrors what arrives over the connection `opened` and writes what `outbox` asks for, until either ends.
async fn serve(
    opened: Opened,
    mirror: &Mirror,
    outbox: &mut Outbox,
    watcher: Watcher<'_>,
) -> Served {
    let Opened { conn, exited, .. } = opened;
    let Connection {
        mut reader,
        mut writer,
        mut driver,
        ..
    } = conn;
    let write = async {
        while let Some(msg) = outbox.next().await {
            if let Err(err) = writer.send(&msg).await {
                // Nothing was written and the connection is as good as before, so only this one request goes unanswered.
                if let TransportError::MinorTooOld { .. } = err {
                    eprintln!("omotty: {err}");
                    continue;
                }
                // The daemon says that the shell exited before it closes the connection, so the reader is given time to come across that.
                tokio::time::sleep(LAST_WORDS).await;
                return Served::Broken(anyhow::Error::from(err).context("write to the daemon"));
            }
        }
        Served::Unwatched
    };
    let read = async {
        let read = mirror_frames(&mut reader, &mut driver, mirror, watcher, exited).await;
        read.unwrap_or_else(Served::Broken)
    };
    tokio::select! {
        served = read => served,
        served = write => served,
    }
}

/// How long a connection that can no longer be written to is still read from.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// Mirrors what arrives over `reader` until the session ends, which one that has `exited` before does with its last screen.
async fn mirror_frames(
    reader: &mut FrameReader<impl AsyncRead + Unpin>,
    driver: &mut ClientDriver,
    mirror: &Mirror,
    watcher: Watcher<'_>,
    exited: bool,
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
                let written = {
                    let mut screen = mirror.screen();
                    screen.apply(&delivered.msg)?;
                    screen.take_pending_clipboard_set()
                };
                if let Some(text) = written.and_then(clipboard_text) {
                    let pane = watcher.pane;
                    let _ = watcher.events.send(AppEvent::ProgramCopied { pane, text });
                }
                if exited && delivered.msg == GridMsg::RehydrateEnd {
                    // Whether the program failed is not among what the daemon tells of a session it has.
                    return Ok(Served::Exited { failed: false });
                }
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
                    PushMsg::SessionExited { status, .. } => {
                        return Ok(Served::Exited {
                            failed: is_failure(status),
                        });
                    }
                    PushMsg::Evicted { reason } => return Ok(Served::TakenAway(reason)),
                    PushMsg::Reattach { .. } | PushMsg::RetargetHost { .. } => continue,
                }
            }
            _ => continue,
        }
        if watcher.events.send(AppEvent::Redraw).is_err() {
            return Ok(Served::Unwatched);
        }
    }
    anyhow::bail!("the daemon closed the connection")
}

/// The text `write` has for the clipboard, or `None` when it is for the selection of X11 alone or no text at all.
fn clipboard_text(write: ClipboardWrite) -> Option<String> {
    if !write.selection.contains(ClipboardSelection::CLIPBOARD) {
        return None;
    }
    String::from_utf8(write.data).ok()
}

#[cfg(test)]
mod tests {
    use felis_protocol::PROTOCOL_MINOR;
    use felis_protocol::caps::ConnectionMode;
    use felis_transport::FrameWriter;
    use omotty_core::domain::pane_id::PaneIds;
    use omotty_core::port::event_sink::Disconnected;

    use super::*;
    use crate::screen_text::screen_text;
    use crate::screen_text::tests::{grid_with, mirrored, row_delta};

    fn dims(rows: u32, cols: u32) -> RequestedDims {
        RequestedDims {
            rows,
            cols,
            pixel_w: 0,
            pixel_h: 0,
        }
    }

    fn typed(byte: u8) -> InputMsg {
        InputMsg::KeyBytes(vec![byte])
    }

    #[test]
    fn only_text_for_the_clipboard_is_told() {
        let write = |selection, data: &[u8]| {
            clipboard_text(ClipboardWrite {
                selection,
                data: data.to_vec(),
            })
        };
        let (clipboard, primary) = (ClipboardSelection::CLIPBOARD, ClipboardSelection::PRIMARY);
        assert_eq!(write(clipboard, "字".as_bytes()).as_deref(), Some("字"));
        assert_eq!(write(clipboard | primary, b"a").as_deref(), Some("a"));
        assert_eq!(write(primary, b"a"), None);
        assert_eq!(write(clipboard, b"\xff"), None);
    }

    #[test]
    fn a_program_fails_with_any_status_but_zero() {
        for (status, failed) in [
            (Some(ExitStatus::Code(0)), false),
            (None, false),
            (Some(ExitStatus::Code(1)), true),
            (Some(ExitStatus::Signal(9)), true),
        ] {
            assert_eq!(is_failure(status), failed, "{status:?}");
        }
    }

    #[test]
    fn a_session_starts_with_the_environment_of_the_app() {
        let base = spawn_args(None, None, dims(24, 80)).env_base.unwrap();
        let path = std::env::var("PATH").unwrap().into_bytes();
        assert!(base.contains(&(b"PATH".to_vec(), path)));
    }

    #[test]
    fn a_program_is_told_the_directory_it_starts_in_and_not_the_one_of_the_app() {
        let variable = |name: &str, value: &str| (name.into(), value.into());
        let of_the_app = || {
            vec![
                variable("PWD", "/app"),
                variable("HOME", "/home"),
                variable("OLDPWD", "/before"),
            ]
        };
        let home = variable("HOME", "/home");
        assert_eq!(
            moved_to(of_the_app(), Some("/srv")),
            [home.clone(), variable("PWD", "/srv")]
        );
        assert_eq!(moved_to(of_the_app(), None), [home]);
        let args = spawn_args(Some("/srv".into()), None, dims(24, 80));
        assert!(args.env_base.unwrap().contains(&variable("PWD", "/srv")));
    }

    #[test]
    fn a_command_takes_the_place_of_the_shell() {
        let command = Command {
            program: "make".to_owned(),
            args: vec!["test".to_owned()],
        };
        let args = spawn_args(Some("/srv".into()), Some(command), dims(24, 80));
        assert_eq!(
            (args.command, args.args),
            ("make".into(), vec!["test".into()])
        );
        assert_eq!(args.cwd, "/srv");
        assert_eq!(spawn_args(None, None, dims(24, 80)).command, "");
    }

    #[tokio::test]
    async fn what_the_pane_asks_for_goes_out_in_order() {
        let (pane, input) = mpsc::unbounded_channel();
        let mut outbox = Outbox::new(input);
        pane.send(typed(b'a')).unwrap();
        pane.send(typed(b'b')).unwrap();
        drop(pane);
        assert_eq!(outbox.next().await, Some(typed(b'a')));
        assert_eq!(outbox.next().await, Some(typed(b'b')));
        assert_eq!(outbox.next().await, None);
    }

    #[tokio::test]
    async fn a_new_connection_hears_the_latest_size_and_nothing_typed_without_one() {
        let (pane, input) = mpsc::unbounded_channel();
        let mut outbox = Outbox::new(input);
        pane.send(typed(b'a')).unwrap();
        pane.send(InputMsg::Resize { dims: dims(30, 90) }).unwrap();
        pane.send(typed(b'b')).unwrap();
        outbox.start_over();
        pane.send(typed(b'c')).unwrap();
        assert_eq!(
            outbox.next().await,
            Some(InputMsg::Resize { dims: dims(30, 90) })
        );
        assert_eq!(outbox.next().await, Some(typed(b'c')));
    }

    #[tokio::test]
    async fn a_new_connection_hears_of_no_size_the_pane_never_asked_for() {
        let (pane, input) = mpsc::unbounded_channel();
        let mut outbox = Outbox::new(input);
        outbox.start_over();
        pane.send(typed(b'c')).unwrap();
        assert_eq!(outbox.next().await, Some(typed(b'c')));
    }

    /// An app that takes every event.
    struct Listening;

    impl EventSink for Listening {
        fn send(&self, _: AppEvent) -> Result<(), Disconnected> {
            Ok(())
        }
    }

    /// Mirrors `messages` from a connection to a session that has `exited` or not, which the daemon closes after them.
    async fn mirror_all(
        messages: &[GridMsg],
        mirror: &Mirror,
        exited: bool,
    ) -> anyhow::Result<Served> {
        let mut sent = Vec::new();
        let mut writer = FrameWriter::new(&mut sent, PROTOCOL_MINOR);
        for message in messages {
            writer.send(message).await?;
        }
        let mut driver = ClientDriver::client(ConnectionMode::Window);
        driver.preface_done();
        driver.handshake_done(ConnectionMode::Window);
        driver.attached();
        let mut reader = FrameReader::new(sent.as_slice());
        let watcher = Watcher {
            pane: PaneIds::default().allocate(),
            events: &Listening,
        };
        mirror_frames(&mut reader, &mut driver, mirror, watcher, exited).await
    }

    #[tokio::test]
    async fn a_session_that_exited_before_ends_once_its_last_screen_is_there() {
        let last = grid_with(1, 4, b"last");
        let messages = [
            GridMsg::RehydrateBegin,
            row_delta(&last),
            GridMsg::RehydrateEnd,
        ];
        let mirror = Mirror::new(1, 4);
        let served = mirror_all(&messages, &mirror, true).await.unwrap();
        assert!(matches!(served, Served::Exited { failed: false }));
        assert_eq!(screen_text(mirror.screen().screen()).rows[0].cells.len(), 4);
        assert!(mirror_all(&messages, &mirror, false).await.is_err());
    }

    #[test]
    fn the_last_screen_stays_until_a_new_connection_sends_what_the_session_shows() {
        let mirror = Mirror::new(1, 4);
        *mirror.screen() = mirrored(&grid_with(1, 4, b"last"));
        let shown = || {
            let screen = mirror.screen();
            let text = screen_text(screen.screen());
            (text.cols, text.rows[0].cells.len())
        };
        mirror.expect_screen(GridDims {
            rows: 2,
            cols: 6,
            pixel_w: 0,
            pixel_h: 0,
        });
        assert_eq!(shown(), (4, 4));
        mirror.screen().apply(&GridMsg::RehydrateBegin).unwrap();
        assert_eq!(shown(), (6, 0));
    }
}
