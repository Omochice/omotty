//! The strip of one window as the app runs it: key presses, daemon events, and opening and closing columns.

use crate::app::dashboard::{Dashboard, Row};
use crate::app::workspace::{CloseRequest, Facts, Workspace};
use crate::domain::pane_id::{PaneId, PaneIds};
use crate::domain::program_status::StatusEvent;
use crate::domain::pty_keys::KeyInput;
use crate::domain::strip::{Closed, Strip};
use crate::domain::strip_keys::{Chord, StripAction, strip_action};
use crate::domain::working_dir::{CwdChange, Locality};
use crate::port::event::{AppEvent, SessionEvent};
use crate::port::terminals::{Start, Terminal, Terminals};

/// Whether the app goes on after something happened to the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// The app goes on.
    Continue,
    /// The app ends.
    Quit,
}

impl From<Closed> for Flow {
    fn from(closed: Closed) -> Self {
        match closed {
            Closed::Remaining => Flow::Continue,
            Closed::Empty => Flow::Quit,
        }
    }
}

/// What one column shows.
pub enum Pane<V> {
    /// A terminal.
    Terminal {
        /// Names the column in the events of the terminal's session.
        id: PaneId,
        /// The terminal itself.
        // Boxed because a terminal outweighs the dashboard marker many times over, and columns move on every insert and swap.
        view: Box<V>,
    },
    /// The dashboard, whose state is kept apart from the column.
    // The dashboard's state lives in `StripApp::dashboard`, so that the column only marks where it sits.
    Dashboard,
}

impl<V: Terminal> Pane<V> {
    fn facts(&self) -> Facts {
        match self {
            Self::Terminal { view, .. } => Facts::Terminal {
                session: view.session(),
            },
            Self::Dashboard => Facts::Dashboard,
        }
    }

    fn terminal_id(&self) -> Option<PaneId> {
        match self {
            Self::Terminal { id, .. } => Some(*id),
            Self::Dashboard => None,
        }
    }
}

/// The workspace of one window, with the terminals it opens and the dashboard listing them.
pub struct StripApp<T: Terminals> {
    workspace: Workspace<Pane<T::Terminal>>,
    dashboard: Dashboard,
    terminals: T,
    ids: PaneIds,
    here: Locality,
}

/// Ends the session of `pane` when it is a terminal.
fn destroy<T: Terminals>(terminals: &mut T, pane: &Pane<T::Terminal>) {
    if let Pane::Terminal { view, .. } = pane {
        terminals.destroy(view);
    }
}

impl<T: Terminals> StripApp<T> {
    /// Opens a strip holding the dashboard and, right of it, a column for each of the `parked` sessions, or one new terminal when there are none.
    ///
    /// Reported directories are shortened against `here`.
    ///
    /// # Errors
    /// Fails when a terminal cannot be opened.
    pub fn with_terminals(terminals: T, here: Locality, parked: &[u128]) -> Result<Self, T::Error> {
        let mut app = Self {
            workspace: Workspace::new(Pane::Dashboard),
            dashboard: Dashboard::default(),
            terminals,
            ids: PaneIds::default(),
            here,
        };
        if parked.is_empty() {
            app.open_terminal(Start::Create)?;
        }
        for &session in parked {
            app.open_terminal(Start::Attach(session))?;
        }
        Ok(app)
    }

    /// Hands a key press to the strip when `chord` is a strip chord, and to the focused pane otherwise.
    ///
    /// `chord` is the press read without the modifiers' effect on the key, or `None` when no chord names the key; `input` is what a terminal receives.
    ///
    /// # Errors
    /// Fails when the press asks for a terminal that cannot be opened, leaving the strip as it was.
    pub fn key(&mut self, chord: Option<Chord<'_>>, input: &KeyInput) -> Result<Flow, T::Error> {
        if let Some(action) = chord.and_then(strip_action) {
            return self.apply(action);
        }
        let picked = match self.workspace.strip().focused() {
            Some(Pane::Terminal { view, .. }) => {
                view.key(input);
                None
            }
            Some(Pane::Dashboard) => chord.and_then(|chord| self.dashboard.key(chord)),
            None => None,
        };
        if let Some(picked) = picked {
            self.workspace
                .focus_where(|pane| pane.terminal_id() == Some(picked));
        }
        Ok(Flow::Continue)
    }

    /// Keeps up with what `event` reports.
    pub fn handle(&mut self, event: AppEvent) -> Flow {
        match event {
            AppEvent::Terminal {
                event: SessionEvent::Updated,
                ..
            } => Flow::Continue,
            AppEvent::Terminal {
                pane,
                event: SessionEvent::Closed(_),
            } => self.session_closed(pane),
            AppEvent::Status(event) => {
                self.record_status(event);
                Flow::Continue
            }
            AppEvent::Cwd(change) => {
                self.record_cwd(change);
                Flow::Continue
            }
        }
    }

    /// The window title for the focused pane.
    pub fn title(&self) -> String {
        self.workspace.title(Pane::facts)
    }

    /// Lists the columns on the dashboard as they are now.
    ///
    /// The dashboard's keys act on the rows listed last, so this is called before the dashboard is shown.
    pub fn list_columns_on_the_dashboard(&mut self) {
        let rows = self
            .workspace
            .rows(Pane::facts)
            .into_iter()
            .filter_map(|(pane, content)| {
                Some(Row {
                    key: pane.terminal_id()?,
                    content,
                })
            })
            .collect();
        self.dashboard.set_rows(rows);
    }

    /// The panes in their columns.
    pub fn strip(&self) -> &Strip<Pane<T::Terminal>> {
        self.workspace.strip()
    }

    /// The panes from left to right for painting, with the dashboard state the dashboard column shows.
    pub fn panes_mut(&mut self) -> (impl Iterator<Item = &mut Pane<T::Terminal>>, &Dashboard) {
        (self.workspace.strip_mut().items_mut(), &self.dashboard)
    }

    /// Leaves the sessions of open columns in the daemon, handing back the terminals to wait on the closed ones.
    pub fn into_terminals(self) -> T {
        // Open sessions are not destroyed, so that quitting the app keeps them for a later attach, as closing a felis window does.
        self.terminals
    }

    /// Closes the column of the terminal named `pane`, whose session has ended.
    ///
    /// A pane no longer in the strip, such as one already closed by the user, is ignored.
    fn session_closed(&mut self, pane: PaneId) -> Flow {
        let Some((index, item)) = self
            .workspace
            .strip()
            .items()
            .enumerate()
            .find(|(_, item)| item.terminal_id() == Some(pane))
        else {
            return Flow::Continue;
        };
        // The daemon keeps a session whose shell has exited, listed as exited, until it is destroyed.
        destroy(&mut self.terminals, item);
        self.workspace.strip_mut().close(index).into()
    }

    /// Keeps what the status feed reported.
    fn record_status(&mut self, event: StatusEvent) {
        match event {
            StatusEvent::Changed { session, records } => {
                self.workspace.record_status(session, records);
            }
            StatusEvent::Unavailable(reason) => self.dashboard.set_unavailable(reason),
        }
    }

    /// Keeps the directory the cwd feed reported.
    fn record_cwd(&mut self, change: CwdChange) {
        self.workspace.record_cwd(change, &self.here);
    }

    fn apply(&mut self, action: StripAction) -> Result<Flow, T::Error> {
        match action {
            StripAction::FocusLeft => self.workspace.strip_mut().focus_left(),
            StripAction::FocusRight => self.workspace.strip_mut().focus_right(),
            StripAction::MoveLeft => self.workspace.strip_mut().move_left(),
            StripAction::MoveRight => self.workspace.strip_mut().move_right(),
            StripAction::CycleWidth => self.workspace.strip_mut().cycle_width(),
            StripAction::Open => self.open_terminal(Start::Create)?,
            StripAction::Close => return Ok(self.close_focused()),
        }
        Ok(Flow::Continue)
    }

    fn open_terminal(&mut self, start: Start) -> Result<(), T::Error> {
        let id = self.ids.allocate();
        let view = Box::new(self.terminals.open(id, start)?);
        self.workspace.strip_mut().open(Pane::Terminal { id, view });
        Ok(())
    }

    fn close_focused(&mut self) -> Flow {
        match self.workspace.close_request(Pane::facts) {
            CloseRequest::Quit => Flow::Quit,
            CloseRequest::Keep => Flow::Continue,
            CloseRequest::Close => {
                if let Some(pane) = self.workspace.strip().focused() {
                    destroy(&mut self.terminals, pane);
                }
                self.workspace.strip_mut().close_focused().into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;
    use crate::domain::pty_keys::Key;
    use crate::domain::strip_keys::Modifiers;

    /// What the fake terminals were asked to do, shared with the test that drives the app.
    #[derive(Default)]
    struct Log {
        opened: Vec<(PaneId, Start)>,
        /// One per opened terminal, set by the test once the daemon has answered for it.
        sessions: Vec<Rc<Cell<Option<u128>>>>,
        destroyed: Vec<Option<u128>>,
        keys: Vec<KeyInput>,
        refuse_next_open: bool,
    }

    struct FakeTerminal {
        session: Rc<Cell<Option<u128>>>,
        log: Rc<RefCell<Log>>,
    }

    impl Terminal for FakeTerminal {
        fn session(&self) -> Option<u128> {
            self.session.get()
        }

        fn key(&self, input: &KeyInput) {
            self.log.borrow_mut().keys.push(input.clone());
        }
    }

    struct FakeTerminals(Rc<RefCell<Log>>);

    #[derive(Debug, PartialEq, Eq)]
    struct Refused;

    impl Terminals for FakeTerminals {
        type Terminal = FakeTerminal;
        type Error = Refused;

        fn open(&mut self, pane: PaneId, start: Start) -> Result<FakeTerminal, Refused> {
            let mut log = self.0.borrow_mut();
            if std::mem::take(&mut log.refuse_next_open) {
                return Err(Refused);
            }
            let session = Rc::new(Cell::new(None));
            log.opened.push((pane, start));
            log.sessions.push(Rc::clone(&session));
            Ok(FakeTerminal {
                session,
                log: Rc::clone(&self.0),
            })
        }

        fn destroy(&mut self, terminal: &FakeTerminal) {
            self.0.borrow_mut().destroyed.push(terminal.session());
        }
    }

    fn here() -> Locality {
        Locality {
            home: None,
            host: "box".to_owned(),
        }
    }

    fn app_with(parked: &[u128]) -> (StripApp<FakeTerminals>, Rc<RefCell<Log>>) {
        let log = Rc::new(RefCell::new(Log::default()));
        let app = StripApp::with_terminals(FakeTerminals(Rc::clone(&log)), here(), parked)
            .unwrap_or_else(|_| panic!("the fake opens every terminal"));
        (app, log)
    }

    fn chord(modifiers: Modifiers, key: &str) -> Chord<'_> {
        Chord { modifiers, key }
    }

    const ALT: Modifiers = Modifiers {
        control: false,
        alt: true,
        shift: false,
        platform: false,
        function: false,
    };

    const CMD: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: false,
        platform: true,
        function: false,
    };

    fn typed(text: &str) -> KeyInput {
        KeyInput {
            key: Key::Character(text.to_owned()),
            text: Some(text.to_owned()),
            modifiers: Modifiers::default(),
        }
    }

    /// Presses `key` with `modifiers`, as a key that both names a chord and types its text.
    fn press(app: &mut StripApp<FakeTerminals>, modifiers: Modifiers, key: &str) -> Flow {
        let input = KeyInput {
            modifiers,
            ..typed(key)
        };
        app.key(Some(chord(modifiers, key)), &input)
            .unwrap_or_else(|_| panic!("no terminal is opened by {key}"))
    }

    fn focus_dashboard(app: &mut StripApp<FakeTerminals>) {
        while app.strip().focused_index() > 0 {
            press(app, ALT, "h");
        }
    }

    fn unavailable(app: &mut StripApp<FakeTerminals>) -> Option<String> {
        app.panes_mut().1.unavailable().map(str::to_owned)
    }

    #[test]
    fn with_no_parked_session_one_new_terminal_opens_beside_the_dashboard() {
        let (app, log) = app_with(&[]);
        assert_eq!(app.strip().len(), 2);
        let opened: Vec<_> = log
            .borrow()
            .opened
            .iter()
            .map(|(_, start)| *start)
            .collect();
        assert_eq!(opened, vec![Start::Create]);
    }

    #[test]
    fn parked_sessions_are_attached_in_order() {
        let (app, log) = app_with(&[7, 9]);
        assert_eq!(app.strip().len(), 3);
        let opened: Vec<_> = log
            .borrow()
            .opened
            .iter()
            .map(|(_, start)| *start)
            .collect();
        assert_eq!(opened, vec![Start::Attach(7), Start::Attach(9)]);
    }

    #[test]
    fn closing_the_dashboard_keeps_it_while_terminals_remain() {
        let (mut app, log) = app_with(&[]);
        focus_dashboard(&mut app);
        assert_eq!(press(&mut app, CMD, "w"), Flow::Continue);
        assert_eq!(app.strip().len(), 2);
        assert!(log.borrow().destroyed.is_empty());
    }

    #[test]
    fn closing_the_dashboard_once_it_is_alone_ends_the_app() {
        let (mut app, log) = app_with(&[]);
        log.borrow().sessions[0].set(Some(3));
        assert_eq!(press(&mut app, CMD, "w"), Flow::Continue);
        assert_eq!(log.borrow().destroyed, vec![Some(3)]);
        assert_eq!(app.strip().len(), 1);
        assert_eq!(press(&mut app, CMD, "w"), Flow::Quit);
    }

    #[test]
    fn a_closed_session_destroys_its_terminal_and_closes_its_column() {
        let (mut app, log) = app_with(&[7, 9]);
        log.borrow().sessions[0].set(Some(7));
        let (pane, _) = log.borrow().opened[0];
        let flow = app.handle(AppEvent::Terminal {
            pane,
            event: SessionEvent::Closed("the shell exited".to_owned()),
        });
        assert_eq!(flow, Flow::Continue);
        assert_eq!(log.borrow().destroyed, vec![Some(7)]);
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn the_last_terminal_closing_its_session_leaves_the_dashboard_and_the_app_running() {
        let (mut app, log) = app_with(&[]);
        let (pane, _) = log.borrow().opened[0];
        let flow = app.handle(AppEvent::Terminal {
            pane,
            event: SessionEvent::Closed("the shell exited".to_owned()),
        });
        assert_eq!(flow, Flow::Continue);
        assert_eq!(app.strip().len(), 1);
        assert!(matches!(app.strip().focused(), Some(Pane::Dashboard)));
    }

    #[test]
    fn a_terminal_whose_session_never_answered_is_still_handed_over_to_be_destroyed() {
        let (mut app, log) = app_with(&[]);
        let (pane, _) = log.borrow().opened[0];
        app.handle(AppEvent::Terminal {
            pane,
            event: SessionEvent::Closed("refused".to_owned()),
        });
        assert_eq!(log.borrow().destroyed, vec![None]);
        assert_eq!(app.strip().len(), 1);
    }

    #[test]
    fn a_closed_session_of_a_column_already_gone_changes_nothing() {
        let (mut app, log) = app_with(&[]);
        let (pane, _) = log.borrow().opened[0];
        press(&mut app, CMD, "w");
        let flow = app.handle(AppEvent::Terminal {
            pane,
            event: SessionEvent::Closed("the shell exited".to_owned()),
        });
        assert_eq!(flow, Flow::Continue);
        assert_eq!(log.borrow().destroyed.len(), 1);
        assert_eq!(app.strip().len(), 1);
    }

    #[test]
    fn enter_on_the_dashboard_focuses_the_column_of_the_selected_row() {
        let (mut app, _log) = app_with(&[1, 2, 3]);
        focus_dashboard(&mut app);
        app.list_columns_on_the_dashboard();
        press(&mut app, Modifiers::default(), "j");
        press(&mut app, Modifiers::default(), "enter");
        assert_eq!(app.strip().focused_index(), 2);
    }

    #[test]
    fn the_dashboard_keys_act_on_the_rows_listed_last() {
        let (mut app, _log) = app_with(&[1]);
        focus_dashboard(&mut app);
        press(&mut app, Modifiers::default(), "enter");
        assert_eq!(app.strip().focused_index(), 0);
    }

    #[test]
    fn a_terminal_that_fails_to_open_is_reported_and_the_app_goes_on() {
        let (mut app, log) = app_with(&[]);
        log.borrow_mut().refuse_next_open = true;
        let input = KeyInput {
            modifiers: ALT,
            ..typed("c")
        };
        assert_eq!(app.key(Some(chord(ALT, "c")), &input).err(), Some(Refused));
        assert_eq!(app.strip().len(), 2);
        assert_eq!(press(&mut app, ALT, "c"), Flow::Continue);
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn a_terminal_that_fails_to_open_at_start_fails_the_start() {
        let log = Rc::new(RefCell::new(Log {
            refuse_next_open: true,
            ..Log::default()
        }));
        let started = StripApp::with_terminals(FakeTerminals(log), here(), &[]);
        assert!(matches!(started, Err(Refused)));
    }

    #[test]
    fn a_key_that_is_no_strip_chord_goes_to_the_focused_terminal() {
        let (mut app, log) = app_with(&[]);
        press(&mut app, Modifiers::default(), "a");
        press(&mut app, ALT, "h");
        press(&mut app, Modifiers::default(), "b");
        assert_eq!(log.borrow().keys, vec![typed("a")]);
    }

    #[test]
    fn unavailable_status_reaches_the_dashboard() {
        let (mut app, _log) = app_with(&[]);
        assert_eq!(unavailable(&mut app), None);
        let flow = app.handle(AppEvent::Status(StatusEvent::Unavailable(
            "the daemon went away".to_owned(),
        )));
        assert_eq!(flow, Flow::Continue);
        assert_eq!(
            unavailable(&mut app).as_deref(),
            Some("the daemon went away")
        );
    }

    #[test]
    fn a_terminal_is_titled_by_the_directory_its_session_reported() {
        let (mut app, log) = app_with(&[]);
        log.borrow().sessions[0].set(Some(4));
        app.handle(AppEvent::Cwd(CwdChange {
            session: 4,
            cwd: Some("file://box/tmp".to_owned()),
        }));
        assert_eq!(app.title(), "/tmp");
    }
}
