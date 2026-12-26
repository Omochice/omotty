//! One felis session mirrored over its own daemon connection.

use std::cell::Cell;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::Context as _;
use felis_client_core::viewport::ViewportIntent;
use felis_client_core::{ImageShadow, Offer, ShadowScreen};
use felis_protocol::limits::MAX_PASTE_BYTES;
use felis_protocol::messages::{InputMsg, RequestedDims};
use omotty_core::domain::key_stroke::KeyStroke;
use omotty_core::domain::mouse_report::MouseReport;
use omotty_core::domain::pane_id::PaneId;
use omotty_core::domain::parked_sessions::ListedSession;
use omotty_core::domain::screen_text::ScreenText;
use omotty_core::domain::scroll::{PromptJump, Scroll};
use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::EventSink;
use omotty_core::port::terminals::{PagerKey, PasteTooLong, Start};
use tokio::sync::{SetOnce, mpsc};

use crate::dial::Dial;
use crate::history::History;
use crate::kept::{Kept, beyond};
use crate::key_event::{AltKey, key_event};
use crate::link::{self, Mirror, Watcher};
use crate::mouse_event::mouse_event;
use crate::pager_key::pager_key_event;
use crate::viewport;

/// How long a daemon may take to name a new session, which it may have to be started for.
const MAY_BE_NAMED_WITHIN: Duration = Duration::from_secs(10);

/// One felis session attached over its own daemon connection.
///
/// The connection runs on a tokio runtime because the felis transport is tokio IO,
/// which the winit event loop cannot drive.
pub struct Session {
    mirror: Mirror,
    input: mpsc::UnboundedSender<InputMsg>,
    runtime: tokio::runtime::Handle,
    id: Arc<SetOnce<u128>>,
    events: Arc<dyn EventSink>,
    pane: PaneId,
    /// The rows and columns the pane asked for last, which the shadow screen has only while the daemon agrees.
    asked: Option<(u16, u16)>,
    history: Slot<ReadHistory>,
    /// What the terminal goes on with, once it goes on without the session.
    kept: Option<Kept>,
    /// The history to go on with, whose rows are as wide as they came.
    keeping: Slot<Arc<History>>,
    /// Whether that is still awaited, and with it all there is to read.
    awaited: bool,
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
        let id = Arc::new(SetOnce::new());
        let task_id = Arc::clone(&id);
        let task_events = Arc::clone(&events);
        runtime.spawn(async move {
            let end = link::run(
                task_mirror,
                &task_id,
                input_rx,
                Watcher {
                    pane,
                    events: &*task_events,
                },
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
            asked: None,
            history: Slot::default(),
            kept: None,
            keeping: Slot::default(),
            awaited: false,
            intent: Cell::default(),
        }
    }

    /// The daemon's id for the session, once the daemon has created it.
    pub fn id(&self) -> Option<u128> {
        self.id.get().copied()
    }

    /// Ends the session and its shell once the daemon has named it, giving up when it takes too long.
    // The connection is let go of before that, which does not keep the daemon from being asked for the session or from answering.
    pub(crate) fn destroy_once_known(self) -> impl Future<Output = ()> + Send + 'static {
        let id = self.id;
        async move {
            if let Ok(&id) = tokio::time::timeout(MAY_BE_NAMED_WITHIN, id.wait()).await {
                destroy(id).await;
            }
        }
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

    /// Goes on with the screen as it is now, without the session, in the size the pane asked for last.
    pub fn keep_screen(&mut self) {
        let mut kept = Kept::last_screen(self.shadow().screen());
        // The session may have ended before it took that size, and the pane asks no second time.
        if let Some((rows, cols)) = self.asked {
            kept.resize(rows, cols);
        }
        self.kept = Some(kept);
    }

    /// Goes on with the screen as [`Self::keep_screen`] does, and reads everything the session showed for [`Self::take_up_history`], telling with an event whether that worked out.
    ///
    /// Nothing is read of a session the daemon has not named yet.
    pub fn keep_history(&mut self) {
        self.keep_screen();
        // One read for copy mode may lack what the program printed last.
        self.forget_history();
        let Some(session) = self.id() else {
            return;
        };
        self.awaited = true;
        let cols = self.shadow().screen().cols();
        let (slot, events, pane) = (self.keeping.clone(), Arc::clone(&self.events), self.pane);
        self.runtime.spawn(async move {
            let read = History::read(session, cols).await;
            let read = read.map(|history| slot.put(Arc::new(history)));
            let _ = events.send(AppEvent::HistoryKept {
                pane,
                session,
                read: read.map_err(|err| format!("{err:#}")),
            });
        });
    }

    /// Goes on with the history that [`Self::keep_history`] read, if it could be read.
    pub fn take_up_history(&mut self) {
        self.awaited = false;
        let under = usize::try_from(self.shadow().viewport()).unwrap_or(usize::MAX);
        if let (Some(kept), Some(history)) = (&mut self.kept, self.keeping.take()) {
            kept.take_up(history, under);
        }
    }

    /// What the terminal goes on with, or `None` while it follows its session.
    pub fn kept(&self) -> Option<&Kept> {
        self.kept.as_ref()
    }

    /// Has the daemon show another part of the session's history, or the live screen at its bottom.
    pub fn scroll(&self, scroll: Scroll) {
        if let Some(kept) = &self.kept {
            kept.scroll(scroll);
            return;
        }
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
        if let Some(kept) = &self.kept {
            kept.scroll_lines(lines);
            return;
        }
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

    /// Lets go of every history read or asked for so far, so that [`Self::take_history`] hands over only one asked for from now on.
    pub fn forget_history(&mut self) {
        self.history.renew();
    }

    /// Reads everything the session showed, announcing it with an event once [`Self::take_history`] has it.
    ///
    /// A terminal that goes on without the session reads what it kept when the daemon has no more than that.
    /// Any other history that cannot be read is logged and never announced, and one asked for while [`Self::keep_history`] is at it is not announced either.
    pub fn read_history(&self) {
        if self.awaited {
            return;
        }
        let (slot, events, pane) = (self.history.clone(), Arc::clone(&self.events), self.pane);
        if let Some(kept) = &self.kept {
            let mut rows = Arc::clone(kept.rows());
            let asked = self.id().zip(kept.asks_for());
            self.runtime.spawn(async move {
                // The session may go on in the daemon, and a failure is no more than the answer that it does not.
                if let Some((session, cols)) = asked
                    && let Ok(history) = History::read(session, cols).await
                {
                    rows = beyond(&rows, &history);
                }
                slot.put((rows.text(), rows));
                let _ = events.send(AppEvent::HistoryRead { pane });
            });
            return;
        }
        let Some(&session) = self.id.get() else {
            return;
        };
        let cols = self.shadow().screen().cols();
        self.runtime.spawn(async move {
            match History::read(session, cols).await {
                Ok(history) => {
                    // The daemon leaves the history as wide as it was while a full-screen program runs, whatever becomes of the screen.
                    let history = history.laid_out(cols);
                    // Read here rather than when it is taken, because laying out thousands of rows would hold up a frame.
                    let text = history.text();
                    slot.put((text, Arc::new(history)));
                    let _ = events.send(AppEvent::HistoryRead { pane });
                }
                Err(err) => eprintln!("omotty: {err:#}"),
            }
        });
    }

    /// The history read last with its text, unless it was taken before.
    pub fn take_history(&self) -> Option<ReadHistory> {
        self.history.take()
    }

    /// Asks the daemon to resize the session to the given cell grid.
    pub fn resize(&mut self, rows: u16, cols: u16, pixel_w: u32, pixel_h: u32) {
        self.asked = Some((rows, cols));
        // The last screen itself keeps its size, as the cells it would give up are to be had nowhere else.
        if let Some(kept) = &mut self.kept {
            kept.resize(rows, cols);
            return;
        }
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
}

/// A history and its text.
pub type ReadHistory = (ScreenText, Arc<History>);

/// Where what was read last waits to be taken, shared between the read that puts it there and the pane that takes it.
struct Slot<T>(Arc<Mutex<Option<T>>>);

// Derived neither, as that would ask the same of what the slot holds.
impl<T> Clone for Slot<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T> Slot<T> {
    /// Leaves the reads under way to write into a slot nobody takes from.
    fn renew(&mut self) {
        *self = Self::default();
    }

    fn put(&self, read: T) {
        *self.lock() = Some(read);
    }

    fn take(&self) -> Option<T> {
        self.lock().take()
    }

    fn lock(&self) -> MutexGuard<'_, Option<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Asks the daemon to end the session `id` and its shell.
///
/// Dropping the connection is not enough, because the daemon keeps a detached session alive for a later attach.
/// A failure is told on stderr, as nothing on screen shows the session any more.
pub(crate) async fn destroy(id: u128) {
    let result = async {
        let mut conn = Dial::OnlyRunning.connect(Offer::ops()).await?;
        conn.destroy_session(format!("{id:032x}"))
            .await
            .context("destroy the session")?;
        anyhow::Ok(())
    }
    .await;
    if let Err(err) = result {
        eprintln!("omotty: {err:#}");
    }
}

/// The sessions the local daemon has, whoever they belong to.
///
/// # Errors
/// Fails when the daemon cannot be reached or does not answer.
pub(crate) async fn sessions() -> anyhow::Result<Vec<ListedSession>> {
    let mut conn = Dial::OrSpawn.connect(Offer::ops()).await?;
    Ok(conn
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
        .collect())
}

#[cfg(test)]
mod tests {
    use felis_protocol::messages::GridMsg;
    use omotty_core::domain::pane_id::PaneIds;
    use omotty_core::port::event_sink::Disconnected;

    use super::*;

    struct Deaf;

    impl EventSink for Deaf {
        fn send(&self, _: AppEvent) -> Result<(), Disconnected> {
            Err(Disconnected)
        }
    }

    /// A session of 24 rows and 80 columns whose daemon is never dialled.
    fn undialled() -> Session {
        // Nothing drives the runtime, so the connection is never made.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        Session::spawn(
            runtime.handle(),
            Arc::new(Deaf),
            PaneIds::default().allocate(),
            Start::Create { cwd: None },
            Vec::new(),
            24,
            80,
        )
    }

    fn kept_size(session: &Session) -> (u16, u16) {
        let kept = session.kept().unwrap();
        (kept.height(), kept.rows().cols())
    }

    #[test]
    fn a_session_that_ends_before_it_took_the_size_of_its_pane_is_kept_in_that_size() {
        let mut session = undialled();
        session.resize(10, 40, 400, 200);
        session
            .shadow()
            .apply(&GridMsg::RehydrateBegin)
            .expect("the screen starts anew in the size of the session");
        assert_eq!(session.shadow().screen().rows(), 24);
        session.keep_screen();
        assert_eq!(kept_size(&session), (10, 40));
    }

    #[test]
    fn a_session_that_ends_before_its_pane_has_a_size_is_kept_in_its_own() {
        let mut session = undialled();
        session.keep_screen();
        assert_eq!(kept_size(&session), (24, 80));
    }

    #[test]
    fn a_history_asked_for_before_the_slot_was_renewed_is_not_handed_over() {
        let mut slot = Slot::default();
        let reading = slot.clone();
        slot.renew();
        reading.put(1);
        assert_eq!(slot.take(), None);
        slot.clone().put(2);
        assert_eq!(slot.take(), Some(2));
    }
}
