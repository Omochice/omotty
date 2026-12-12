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
