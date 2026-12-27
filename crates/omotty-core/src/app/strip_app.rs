//! The strip of one window as the app runs it: key presses, daemon events, and opening and closing columns.

mod dropping_down;
mod editing;
mod pointing;

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use editing::{Edit, Written};

use crate::app::call;
use crate::app::closed_columns::{ClosedColumn, ClosedColumns, Place};
use crate::app::column_finder::{Candidate, ColumnFinder};
use crate::app::dashboard::{Dashboard, Row, terminal_headline};
use crate::app::drop_down::Slot;
use crate::app::notice::Notice;
use crate::app::page_control::{PageAsks, PageControl};
use crate::app::restore::{self, Beginning, Opening};
use crate::app::terminal_control::{Pressed, TerminalControl, TerminalKeyFailed};
use crate::app::workspace::{CloseRequest, Facts, Workspace};
use crate::domain::attention::{Attention, Gaze};
use crate::domain::display_text;
use crate::domain::focus_trail::FocusTrail;
use crate::domain::font_size::{FontSize, FontSizeChange};
use crate::domain::key_input::{Key, reaches_program};
use crate::domain::key_stroke::KeyStroke;
use crate::domain::pane_id::{PaneId, PaneIds};
use crate::domain::parked_sessions::ListedSession;
use crate::domain::program_status::{Record, StatusEvent};
use crate::domain::settings::Settings;
use crate::domain::strip::{Column, Strip};
use crate::domain::strip_keys::{Chord, ColumnNumber, StripAction};
use crate::domain::working_dir::Locality;
use crate::port::clipboard::Clipboard;
use crate::port::column_request::{Answer, ColumnRequest, Wanted};
use crate::port::desktop::Desktop;
use crate::port::event::AppEvent;
use crate::port::pages::{Page, Pages, Url};
use crate::port::strip_store::{SavedPane, SavedStrip, SavedTerminal, StripStore};
use crate::port::terminals::{Command, Lost, SessionEnd, Start, Terminal, Terminals};

/// How many of the columns programs asked for may be open at a time.
// Counted over all of them rather than per terminal, because a program can ask for terminals and have each of those ask in turn.
const MOST_REQUESTED: usize = 16;

/// Whether the app goes on after something happened to the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// The app goes on.
    Continue,
    /// The app ends.
    Quit,
}

/// Why a key press did not do what it asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFailed<TE, PE, CE> {
    /// A terminal could not be opened.
    Terminal(TE),
    /// A page could not be opened.
    Page(PE),
    /// The clipboard could not be used.
    Clipboard(CE),
    /// The text on the clipboard is more than a terminal takes in one paste.
    PasteTooLong,
}

impl<TE: fmt::Display, PE: fmt::Display, CE: fmt::Display> fmt::Display for KeyFailed<TE, PE, CE> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The alternate form, in which an error that has causes names them too.
        match self {
            Self::Terminal(err) => write!(f, "the terminal could not be opened: {err:#}"),
            Self::Page(err) => write!(f, "the page could not be opened: {err:#}"),
            Self::Clipboard(err) => write!(f, "the clipboard could not be used: {err:#}"),
            Self::PasteTooLong => f.write_str("the text on the clipboard is too long to paste"),
        }
    }
}

impl<TE, PE, CE> From<TerminalKeyFailed<CE>> for KeyFailed<TE, PE, CE> {
    fn from(failed: TerminalKeyFailed<CE>) -> Self {
        match failed {
            TerminalKeyFailed::Clipboard(err) => Self::Clipboard(err),
            TerminalKeyFailed::PasteTooLong => Self::PasteTooLong,
        }
    }
}

/// What a key press handed to the strip comes to.
type KeyResult<T, P, C> =
    Result<Flow, KeyFailed<<T as Terminals>::Error, <P as Pages>::Error, <C as Clipboard>::Error>>;

/// What the strip of a window shows in one column.
type PaneOf<T, P> = Pane<<T as Terminals>::Terminal, <P as Pages>::Page>;

/// What omotty knows of the session of a terminal by itself, as the terminal knows only what the daemon has answered.
#[derive(Debug, Clone, Default)]
pub struct Origin {
    /// The session the terminal was to attach to.
    session: Option<u128>,
    /// The command the session runs in place of a shell, as a program asked for.
    command: Option<Command>,
    /// Whether the command has ended, which leaves nothing to come back to.
    ended: bool,
    /// The directory the command was started in, or the one the shell was last known to be in.
    // Kept apart from what the sessions report, because the daemon forgets a session it lost.
    directory: Option<PathBuf>,
}

impl Origin {
    fn of(start: &Start) -> Self {
        match start {
            Start::Create { cwd } => Self {
                directory: cwd.clone(),
                ..Self::default()
            },
            Start::Run { cwd, command } => Self {
                command: Some(command.clone()),
                directory: Some(cwd.clone()),
                ..Self::default()
            },
            Start::Attach(session) => Self {
                session: Some(*session),
                ..Self::default()
            },
        }
    }

    /// The command to offer to run again on a terminal under `control`, which lost it before it ended.
    fn cut_off(&self, control: &TerminalControl) -> Option<&Command> {
        let gone = control.lost().is_some_and(|lost| !lost.may_go_on);
        self.command.as_ref().filter(|_| gone && !self.ended)
    }

    /// What to tell the user over a terminal under `control` that lost its session.
    pub fn notice(&self, control: &TerminalControl) -> Option<String> {
        let (Some(command), Some(lost)) = (self.cut_off(control), control.lost()) else {
            return control.notice();
        };
        let words: Vec<&str> = std::iter::once(&command.program)
            .chain(&command.args)
            .map(String::as_str)
            .collect();
        let command = display_text::line(&words.join(" ")).unwrap_or_else(|| "it".to_owned());
        Some(format!(
            "the session is gone: {} · Enter runs {command} again · Escape starts a new shell",
            lost.reason
        ))
    }
}

/// Whether what `action` does is seen in the columns.
fn is_among_columns(action: StripAction) -> bool {
    match action {
        StripAction::FocusLeft
        | StripAction::FocusRight
        | StripAction::MoveLeft
        | StripAction::MoveRight
        | StripAction::CycleWidth
        | StripAction::Open
        | StripAction::OpenPage
        | StripAction::FocusNumber(_)
        | StripAction::FocusDashboard
        | StripAction::FocusPrevious
        | StripAction::BringBack => true,
        // What the finder is asked for puts the terminal away, and not before anything is.
        StripAction::FindColumn
        | StripAction::Close
        | StripAction::FontSize(_)
        | StripAction::DropDown => false,
    }
}

/// What a terminal that lost its session gets in its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InPlace {
    /// The same session when it may go on, and otherwise a new one that runs the same.
    Same,
    /// A new shell.
    Shell,
}

/// What a window can start from.
pub struct Past {
    /// Where the columns of earlier windows are kept, and those of this one from now on.
    pub store: Box<dyn StripStore>,
    /// The sessions the daemon has, or `None` when it could not be asked.
    pub sessions: Option<Vec<ListedSession>>,
}

/// What one column shows.
pub enum Pane<V, W> {
    /// A terminal.
    Terminal {
        /// Names the column in the events of the terminal's session.
        id: PaneId,
        /// The terminal itself.
        // Boxed because a terminal outweighs the dashboard marker many times over, and columns move on every insert and swap.
        view: Box<V>,
        /// The keys omotty answers to on the terminal, and the copy mode they start.
        // Boxed for the same reason.
        control: Box<TerminalControl>,
        /// Where its session came from.
        origin: Origin,
    },
    /// A web page.
    Page {
        /// Names the column in the events of the page.
        id: PaneId,
        /// The page itself.
        // Boxed for the same reason.
        view: Box<W>,
        /// The keys of the page and what they have open over it.
        control: PageControl,
        /// Which terminal's program asked for the page, for the user to read until they press a key on it.
        asked_by: Option<String>,
    },
    /// The dashboard, whose state is kept in `StripApp` so that the column only says where it sits.
    Dashboard,
}

impl<V: Terminal, W: Page> Pane<V, W> {
    fn facts(&self) -> Facts {
        match self {
            Self::Terminal { .. } => Facts::Terminal {
                session: self.session(),
            },
            Self::Page { view, .. } => Facts::Page {
                title: view.title(),
            },
            Self::Dashboard => Facts::Dashboard,
        }
    }

    fn terminal_id(&self) -> Option<PaneId> {
        match self {
            Self::Terminal { id, .. } => Some(*id),
            Self::Page { .. } | Self::Dashboard => None,
        }
    }

    /// The session shown, from when it is asked for rather than from when the daemon has answered.
    fn session(&self) -> Option<u128> {
        match self {
            Self::Terminal { view, origin, .. } => view.session().or(origin.session),
            Self::Page { .. } | Self::Dashboard => None,
        }
    }

    fn id(&self) -> Option<PaneId> {
        match self {
            Self::Terminal { id, .. } | Self::Page { id, .. } => Some(*id),
            Self::Dashboard => None,
        }
    }
}

/// The workspace of one window, with the terminals and pages it opens and the dashboard listing the terminals.
pub struct StripApp<T: Terminals, P: Pages, C: Clipboard> {
    workspace: Workspace<Pane<T::Terminal, P::Page>>,
    // Declared right after the workspace because fields drop in declaration order, and the pages in the columns must go before the engine that drew them.
    pages: P,
    settings: Settings,
    font_size: FontSize,
    dashboard: Dashboard,
    notice: Notice,
    terminals: T,
    ids: PaneIds,
    /// The columns opened because a program asked, some of which may be closed by now.
    requested: Vec<PaneId>,
    clipboard: C,
    desktop: Desktop,
    attention: Attention,
    window_focused: bool,
    here: Locality,
    /// The columns by the names of their panes, of which the dashboard has none.
    trail: FocusTrail<Option<PaneId>>,
    finder: Option<ColumnFinder>,
    closed: ClosedColumns,
    /// The text of a page while the editor over the columns has it.
    edit: Option<Edit>,
    /// The texts that pages were given and have not answered for.
    written: Vec<Written>,
    store: Box<dyn StripStore>,
    /// What the store was asked to keep last.
    kept: Option<SavedStrip>,
    /// Whether the store refused what it was asked to keep last.
    keeping_fails: bool,
}

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Opens a strip of the columns that earlier windows left behind in `past`, or of the dashboard and one new terminal when there are none.
    ///
    /// Reported directories are shortened against `here`, whose home directory is where a new shell starts unless a terminal has focus.
    /// What is copied out of a terminal goes on `clipboard`, and `desktop` is what the app reaches outside its window.
    ///
    /// Hands back what the user is to be told of what did not come back.
    ///
    /// # Errors
    /// Fails when a terminal cannot be opened.
    pub fn start(
        terminals: T,
        pages: P,
        clipboard: C,
        desktop: Desktop,
        settings: Settings,
        here: Locality,
        past: Past,
    ) -> Result<(Self, Vec<String>), T::Error>
    where
        P::Error: fmt::Display,
    {
        let Past {
            mut store,
            sessions,
        } = past;
        let mut recalled = store.recall();
        let mut problems = std::mem::take(&mut recalled.problems);
        let mut app = Self {
            workspace: Workspace::new(Pane::Dashboard),
            pages,
            font_size: settings.font_size,
            settings,
            dashboard: Dashboard::default(),
            notice: Notice::default(),
            terminals,
            ids: PaneIds::default(),
            requested: Vec::new(),
            clipboard,
            desktop,
            attention: Attention::default(),
            window_focused: false,
            here,
            trail: FocusTrail::default(),
            finder: None,
            closed: ClosedColumns::default(),
            edit: None,
            written: Vec::new(),
            store,
            kept: None,
            keeping_fails: false,
        };
        let Beginning { columns, drop_down } = restore::beginning(recalled, sessions);
        problems.extend(app.restore(columns)?);
        if let Some(terminal) = drop_down {
            let terminal = app.attach_again(terminal)?;
            app.workspace.drop_down_mut().hold(Slot::Shell, terminal);
        }
        if app.workspace.strip().len() == 1 {
            app.open_new_terminal(app.new_shell_directory())?;
        }
        app.follow_focus();
        Ok((app, problems))
    }

    /// Opens the columns of `strip` in place of those there are, telling which could not be opened.
    fn restore(&mut self, strip: Strip<Opening>) -> Result<Vec<String>, T::Error>
    where
        P::Error: fmt::Display,
    {
        let mut problems = Vec::new();
        let mut opened = Vec::new();
        let mut focused = 0;
        let was_focused = strip.focused_index();
        for (index, Column { item, width }) in strip.into_columns().into_iter().enumerate() {
            let item = match item {
                Opening::Dashboard => Pane::Dashboard,
                Opening::Session(terminal) => self.attach_again(terminal)?,
                Opening::Shell(directory) => {
                    let cwd = directory.or_else(|| self.here.home.clone());
                    self.terminal(Start::Create { cwd })?
                }
                Opening::Page(url) => match self.load_again(url.clone()) {
                    Ok(page) => page,
                    // The window is of use without the page.
                    Err(err) => {
                        problems.push(format!("{url} could not be opened again: {err:#}"));
                        continue;
                    }
                },
            };
            if index <= was_focused {
                focused = opened.len();
            }
            opened.push(Column { item, width });
        }
        *self.workspace.strip_mut() = Strip::of(opened, focused);
        Ok(problems)
    }

    /// Has the columns kept for the next start as they are now, unless they are kept like that already.
    ///
    /// # Errors
    /// Fails with a reason for the user to read when they cannot be kept, and says so once until it works again.
    pub fn keep_columns(&mut self) -> Result<(), String> {
        let now = self.saved_strip();
        if self.kept.as_ref() == Some(&now) {
            return Ok(());
        }
        let kept = self.store.keep(&now);
        // Also after a refusal, so that the same columns are not tried again on every event.
        self.kept = Some(now);
        let failed_before = std::mem::replace(&mut self.keeping_fails, kept.is_err());
        if failed_before { Ok(()) } else { kept }
    }

    /// The columns as they are now, without those of which nothing is known yet to come back to.
    fn saved_strip(&self) -> SavedStrip {
        let strip = self.workspace.strip();
        let mut columns = Vec::new();
        let mut focused = 0;
        for (index, column) in strip.columns().iter().enumerate() {
            let Some(item) = self.saved(&column.item) else {
                continue;
            };
            if index <= strip.focused_index() {
                focused = columns.len();
            }
            columns.push(Column {
                item,
                width: column.width,
            });
        }
        let over = self.workspace.drop_down().held(Slot::Shell);
        SavedStrip {
            columns,
            focused,
            drop_down: over.and_then(|pane| self.saved_terminal(pane)),
            closing: self.closed.sessions().collect(),
        }
    }

    /// Hands a key press to the strip when `chord` is a strip chord, and to the focused pane otherwise.
    ///
    /// `chord` is the press read without the modifiers' effect on the key, or `None` when no chord names the key; a terminal receives `stroke` unless copy mode claims it, a page unless its keys claim it.
    /// The notice over the window goes away with the press.
    ///
    /// # Errors
    /// Fails when the press asks for a column that cannot be opened, leaving the strip as it was, or for a copy or paste the clipboard or the terminal refuses.
    pub fn key(&mut self, chord: Option<Chord<'_>>, stroke: &KeyStroke) -> KeyResult<T, P, C> {
        // A modifier pressed alone is no more than the start of a chord, so the user has not gone on yet.
        if !stroke.input.key.is_modifier() {
            self.notice.clear();
        }
        let flow = self.press(chord, stroke);
        self.follow_focus();
        flow
    }

    /// Hands a key release to the page its press went to, which a script in it may listen for; no other pane wants releases.
    ///
    /// The focus may have moved since the press, so the release goes by where the press went rather than by where the focus is.
    pub fn key_released(&mut self, stroke: &KeyStroke) {
        // Each control is asked rather than a map from key to page kept here, so that a press is forgotten with the page that closes on it.
        for pane in self.workspace.panes_mut() {
            if let Pane::Page { view, control, .. } = pane {
                control.key(
                    view.as_ref(),
                    self.desktop.browser.as_ref(),
                    &self.settings.keys.page,
                    None,
                    stroke,
                );
            }
        }
    }

    /// Notes whether the window has the keyboard, without which the user is taken to look at something else.
    ///
    /// A window is taken not to have it until told otherwise.
    pub fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
    }

    /// Focuses the column named `pane`, putting away the terminal over the columns, or stays put when no column has that name.
    pub fn focus_pane(&mut self, pane: PaneId) {
        self.workspace.focus_where(|item| item.id() == Some(pane));
        self.follow_focus();
    }

    /// Acts on the prompt open over the pane that has the keys and closes it; nothing happens when no prompt is open.
    pub fn submit_prompt(&mut self) {
        match self.workspace.focused_mut() {
            Some(Pane::Page { view, control, .. }) => control.submit(view.as_ref()),
            Some(Pane::Terminal { control, .. }) => {
                if let Some(copying) = control.copying_mut() {
                    copying.submit_prompt();
                }
            }
            Some(Pane::Dashboard) | None => {}
        }
    }

    /// Closes the prompt open over the pane that has the keys, and whatever else is open over a page.
    pub fn dismiss_prompt(&mut self) {
        match self.workspace.focused_mut() {
            Some(Pane::Page { control, .. }) => control.dismiss(),
            Some(Pane::Terminal { control, .. }) => {
                if let Some(copying) = control.copying_mut() {
                    copying.dismiss_prompt();
                }
            }
            Some(Pane::Dashboard) | None => {}
        }
    }

    /// The text of the prompt open over the pane that has the keys, for the UI to edit in place.
    pub fn prompt_mut(&mut self) -> Option<&mut String> {
        match self.workspace.focused_mut()? {
            Pane::Page { control, .. } => control.prompt_mut(),
            Pane::Terminal { control, .. } => {
                let (_, text) = control.copying_mut()?.prompt_mut()?;
                Some(text)
            }
            Pane::Dashboard => None,
        }
    }

    /// Opens `url` in a new page column right of the focused one.
    ///
    /// # Errors
    /// Fails when the page cannot be opened, leaving the strip as it was.
    pub fn open_page(&mut self, url: Url) -> Result<(), P::Error> {
        let id = self.ids.allocate();
        let view = Box::new(self.pages.open(id, url)?);
        self.workspace.drop_down_mut().put_away();
        self.workspace.strip_mut().open(Pane::Page {
            id,
            view,
            control: PageControl::default(),
            asked_by: None,
        });
        self.follow_focus();
        Ok(())
    }

    /// Keeps up with what `event` reports.
    pub fn handle(&mut self, event: AppEvent) -> Flow
    where
        T::Error: fmt::Display,
    {
        match event {
            AppEvent::Redraw => Flow::Continue,
            AppEvent::SessionEnded { pane, end } => self.session_ended(pane, end),
            AppEvent::HistoryRead { pane } => {
                for item in self.workspace.panes_mut() {
                    if let Pane::Terminal {
                        id, view, control, ..
                    } = item
                        && *id == pane
                    {
                        control.history_read(view.as_mut());
                    }
                }
                Flow::Continue
            }
            AppEvent::ProgramCopied { text } => {
                self.copy_for_program(&text);
                Flow::Continue
            }
            AppEvent::Status(StatusEvent::Changed { session, records }) => {
                self.status_changed(session, records);
                Flow::Continue
            }
            AppEvent::Status(StatusEvent::Unavailable(reason)) => {
                self.dashboard.set_unavailable(Some(reason));
                Flow::Continue
            }
            AppEvent::Status(StatusEvent::Available { held }) => {
                self.dashboard.set_unavailable(None);
                self.workspace.hold_statuses(held);
                Flow::Continue
            }
            AppEvent::Cwd(change) => {
                let session = change.session;
                self.workspace.record_cwd(change, &self.here);
                self.remember_directory(session);
                Flow::Continue
            }
            AppEvent::Clickables {
                pane,
                request,
                targets,
            } => {
                let control = self
                    .workspace
                    .strip_mut()
                    .items_mut()
                    .find_map(|item| match item {
                        Pane::Page { id, control, .. } if *id == pane => Some(control),
                        _ => None,
                    });
                if let Some(control) = control {
                    control.clickables(request, targets);
                }
                Flow::Continue
            }
            AppEvent::FieldRead { pane, text } => {
                self.field_read(pane, text);
                Flow::Continue
            }
            AppEvent::FieldWritten { pane, taken } => {
                self.field_written(pane, taken);
                Flow::Continue
            }
            AppEvent::PageRequested { opener } => {
                self.open_requested_page(opener);
                Flow::Continue
            }
            AppEvent::ColumnRequested(ColumnRequest {
                asker,
                wanted,
                reply,
            }) => {
                reply.send(self.open_for_program(asker, wanted));
                Flow::Continue
            }
            AppEvent::PageClosed { pane } => self.page_closed(pane),
        }
    }

    /// Puts `text` on the clipboard for the program that asked, where programs may do so.
    fn copy_for_program(&mut self, text: &str) {
        // Without text there is only what the clipboard holds to lose.
        if self.settings.programs_copy && !text.is_empty() {
            // A refusal is not told, as the user pressed no key for it and the program hears of nothing either way.
            let _ = self.clipboard.copy(text);
        }
    }

    /// What the user is told over the window.
    pub fn notice(&self) -> &Notice {
        &self.notice
    }

    /// What the user is told over the window, for telling them more and for taking it away in time.
    pub fn notice_mut(&mut self) -> &mut Notice {
        &mut self.notice
    }

    /// Ends the sessions of the terminals closed so long before `now` that they can no longer be brought back.
    ///
    /// The time a column can be brought back begins with the first call after it was closed, so this is called after every event, and again at [`Self::closed_until`].
    // Told the time here rather than with each event, because closing a column is the only thing an event does that needs it.
    pub fn end_closed(&mut self, now: Instant) {
        let within = self.settings.bring_back_within;
        for column in self.closed.expire(now, within) {
            if let SavedPane::Terminal(terminal) = column.content {
                self.terminals.destroy(terminal.session);
            }
        }
    }

    /// When [`Self::end_closed`] has something to do next.
    pub fn closed_until(&self) -> Option<Instant> {
        self.closed.until()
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
    pub fn strip(&self) -> &Strip<Pane<T::Terminal, P::Page>> {
        self.workspace.strip()
    }

    /// Whether a column or the terminal over them is named `pane`.
    pub fn has_pane(&self, pane: PaneId) -> bool {
        self.workspace.panes().any(|item| item.id() == Some(pane))
    }

    /// The panes from left to right for painting, with the dashboard state the dashboard column shows.
    pub fn panes_mut(
        &mut self,
    ) -> (
        impl Iterator<Item = &mut Pane<T::Terminal, P::Page>>,
        &Dashboard,
    ) {
        (self.workspace.strip_mut().items_mut(), &self.dashboard)
    }

    /// The engine behind the pages, for what the binary has to ask of it between events.
    pub fn pages(&self) -> &P {
        &self.pages
    }

    /// The engine behind the pages, for what the binary has to tell it between events.
    pub fn pages_mut(&mut self) -> &mut P {
        &mut self.pages
    }

    /// Leaves the sessions of open columns in the daemon and ends those of closed ones, handing back the terminals to wait on the latter.
    ///
    /// The pages close with their columns, before the engine behind them goes.
    pub fn into_terminals(mut self) -> T {
        for session in self.closed.sessions() {
            self.terminals.destroy(session);
        }
        // Open sessions are not destroyed, so that quitting the app keeps them for a later attach, as closing a felis window does.
        self.terminals
    }

    /// Opens the page that the page named `opener` asks for in a column right of it, focused only when `opener` is.
    ///
    /// A page no longer in the strip, such as one the user closed meanwhile, asks for nothing.
    fn open_requested_page(&mut self, opener: PaneId) {
        let asking =
            self.workspace
                .strip()
                .items()
                .enumerate()
                .find_map(|(index, item)| match item {
                    Pane::Page { id, view, .. } if *id == opener => Some((index, view.as_ref())),
                    _ => None,
                });
        let Some((index, page)) = asking else {
            return;
        };
        let id = self.ids.allocate();
        let Some(view) = self.pages.open_requested(id, page) else {
            return;
        };
        let opened = Pane::Page {
            id,
            view: Box::new(view),
            control: PageControl::default(),
            asked_by: None,
        };
        let strip = self.workspace.strip_mut();
        // A page asks whenever its scripts like, so one the user is not on must not take the keys away from where they are typing.
        if index == strip.focused_index() {
            strip.open(opened);
        } else {
            strip.open_right_of(index, opened);
        }
        self.follow_focus();
    }

    /// Keeps `records` as what `session` reports now, and calls the user when that is worth it.
    fn status_changed(&mut self, session: u128, records: Vec<Record>) {
        let news = self.workspace.record_status(session, records);
        // The daemon tells of every session it has, and one without a column here is some other window's to call for.
        let Some(gaze) = self.gaze(session) else {
            return;
        };
        if let Some(status) = self.attention.calls(session, news, gaze) {
            let directory = self.workspace.label(session).map(String::as_str);
            self.desktop
                .notifier
                .notify(&call::notification(&status, directory));
        }
    }

    /// Opens what a program in the terminal showing `asker` wants in a column right of that terminal, leaving the focus where it is.
    fn open_for_program(&mut self, asker: u128, wanted: Wanted) -> Answer {
        // Beside the column under it, as the terminal over the columns has no place among them.
        let under = || self.workspace.strip().focused_index();
        let index = self
            .index_of_session(asker)
            .or_else(|| self.drops_down(asker).then(under));
        let Some(index) = index else {
            return Answer::NotHere;
        };
        let strip = self.workspace.strip();
        self.requested
            .retain(|pane| strip.items().any(|item| item.id() == Some(*pane)));
        if self.requested.len() >= MOST_REQUESTED {
            return Answer::TooMany;
        }
        let id = self.ids.allocate();
        let opened = match wanted {
            Wanted::Page(url) => self.pages.open(id, url).ok().map(|view| Pane::Page {
                id,
                view: Box::new(view),
                control: PageControl::default(),
                asked_by: Some(self.asker_notice(asker)),
            }),
            Wanted::Terminal(start) => {
                let origin = Origin::of(&start);
                self.terminals
                    .open(id, start, self.font_size)
                    .ok()
                    .map(|view| Pane::Terminal {
                        id,
                        view: Box::new(view),
                        control: Box::default(),
                        origin,
                    })
            }
        };
        let Some(opened) = opened else {
            return Answer::Failed;
        };
        self.requested.push(id);
        self.workspace.strip_mut().open_right_of(index, opened);
        Answer::Opened
    }

    /// Tells the user that a program in the terminal showing `session` asked for what they see.
    fn asker_notice(&self, session: u128) -> String {
        let directory = self
            .workspace
            .label(session)
            .and_then(|label| display_text::line(label));
        match directory {
            Some(directory) => format!("opened by the terminal in {directory}"),
            None => "opened by a terminal".to_owned(),
        }
    }

    /// Where the terminal showing `session` is in the strip.
    fn index_of_session(&self, session: u128) -> Option<usize> {
        self.workspace
            .strip()
            .items()
            .position(|item| item.session() == Some(session))
    }

    /// Where the user looks, as seen from the terminal showing `session`, or `None` when no terminal here shows it.
    fn gaze(&self, session: u128) -> Option<Gaze> {
        let shows = |pane: &PaneOf<T, P>| pane.session() == Some(session);
        if !self.workspace.panes().any(shows) {
            return None;
        }
        Some(if !self.window_focused {
            Gaze::Away
        } else if self.workspace.focused().is_some_and(shows) {
            Gaze::Terminal
        } else {
            Gaze::Window
        })
    }

    /// Closes the terminal named `pane` when its shell exited, and keeps it with its last screen when the session was lost or ran a command.
    ///
    /// A pane that is gone, such as one already closed by the user, is ignored.
    fn session_ended(&mut self, pane: PaneId, end: SessionEnd) -> Flow {
        let failed = match end {
            SessionEnd::Exited { failed } => failed,
            SessionEnd::Lost(lost) => {
                for item in self.workspace.panes_mut() {
                    if let Pane::Terminal { id, control, .. } = item
                        && *id == pane
                    {
                        control.lose(lost);
                        break;
                    }
                }
                return Flow::Continue;
            }
        };
        let ended = |item: &PaneOf<T, P>| item.terminal_id() == Some(pane);
        if let Some(slot) = self.workspace.drop_down().slot_where(ended) {
            self.close_drop_down(slot);
            if slot == Slot::Editor {
                self.edited(failed);
            }
            return Flow::Continue;
        }
        let Some(index) = self
            .workspace
            .strip()
            .items()
            .position(|item| item.terminal_id() == Some(pane))
        else {
            return Flow::Continue;
        };
        // Kept, because what a command printed is what it was run for, and nobody typed `exit` to have it gone.
        if let Some(Pane::Terminal {
            view,
            control,
            origin:
                Origin {
                    command: Some(_),
                    ended,
                    ..
                },
            ..
        }) = self.workspace.strip_mut().items_mut().nth(index)
        {
            if let Some(session) = view.session() {
                self.terminals.destroy(session);
            }
            *ended = true;
            control.lose(Lost {
                reason: "its command ended".to_owned(),
                may_go_on: false,
            });
            return Flow::Continue;
        }
        // Closed as the user would close it, because the daemon keeps a session whose shell has exited, listed as exited, until it is destroyed.
        self.close_column(index)
    }

    /// Closes the column of the page named `pane`, which closed itself.
    ///
    /// A pane no longer in the strip, such as one already closed by the user, is ignored.
    fn page_closed(&mut self, pane: PaneId) -> Flow {
        // Whoever opened it, because the engine has ended the page already and a column kept for it could only show its last picture.
        let closed = self
            .workspace
            .strip()
            .items()
            .position(|item| matches!(item, Pane::Page { id, .. } if *id == pane));
        match closed {
            Some(index) => self.close_column(index),
            None => Flow::Continue,
        }
    }

    /// Closes the column at `index`, whose content ended by itself, leaving the focus where it is when another column has it.
    fn close_column(&mut self, index: usize) -> Flow {
        if let Some(closed) = self.workspace.strip_mut().close(index) {
            self.release(closed);
        }
        self.follow_focus();
        self.flow()
    }

    fn press(&mut self, chord: Option<Chord<'_>>, stroke: &KeyStroke) -> KeyResult<T, P, C> {
        if self.finder.is_some() {
            self.press_in_finder(chord, stroke);
            return Ok(Flow::Continue);
        }
        if let Some(action) = chord.and_then(|chord| self.settings.keys.strip.action(chord)) {
            return self.apply(action);
        }
        let mut typed_into = None;
        let mut reopen = None;
        let mut follow = None;
        let mut asks = PageAsks::Nothing;
        let picked = match self.workspace.focused_mut() {
            Some(Pane::Terminal {
                view,
                control,
                origin,
                ..
            }) => {
                let action = chord.and_then(|chord| self.settings.keys.terminal.action(chord));
                let pressed = control.key(
                    view.as_mut(),
                    action,
                    &self.settings.keys.copy_mode,
                    stroke,
                    &mut self.clipboard,
                )?;
                typed_into = match pressed {
                    // A modifier pressed alone is where a strip chord starts, so it says nothing of the user having read the terminal.
                    Pressed::Terminal => view.session().filter(|_| reaches_program(&stroke.input)),
                    // Starting copy mode or scrolling gives the program nothing, yet setting out to read the terminal says as much as typing into it.
                    Pressed::EnteredCopyMode
                    | Pressed::Pasted
                    | Pressed::Scrolled
                    | Pressed::Links => view.session(),
                    Pressed::Nowhere => {
                        // Only Escape, because a key typed without looking would otherwise take the last screen of the command away.
                        reopen = (stroke.input.key == Key::Escape
                            && origin.cut_off(control).is_some())
                        .then_some(InPlace::Shell);
                        None
                    }
                    Pressed::CopyMode => None,
                    Pressed::Reopen => {
                        reopen = Some(InPlace::Same);
                        None
                    }
                    Pressed::Follow(url) => {
                        follow = Some(url);
                        None
                    }
                };
                None
            }
            Some(Pane::Page {
                view,
                control,
                asked_by,
                ..
            }) => {
                // A modifier pressed alone may be on its way to a strip chord that leaves the page.
                if reaches_program(&stroke.input) {
                    *asked_by = None;
                }
                asks = control.key(
                    view.as_ref(),
                    self.desktop.browser.as_ref(),
                    &self.settings.keys.page,
                    chord,
                    stroke,
                );
                None
            }
            Some(Pane::Dashboard) => chord.and_then(|chord| self.dashboard.key(chord)),
            None => None,
        };
        // A key typed into a terminal rather than focus landing on it, because focus also passes over a terminal on the way to another and rests on one the user has walked away from.
        if let Some(session) = typed_into {
            self.see(session);
        }
        if let Some(in_place) = reopen {
            self.reopen_focused(in_place).map_err(KeyFailed::Terminal)?;
        }
        if let Some(url) = follow {
            self.open_page(url).map_err(KeyFailed::Page)?;
        }
        if asks == PageAsks::EditField {
            self.edit_field();
        }
        if let Some(picked) = picked {
            self.workspace
                .focus_where(|pane| pane.terminal_id() == Some(picked));
        }
        Ok(Flow::Continue)
    }

    /// Notes that the user has looked at the terminal showing `session`.
    fn see(&mut self, session: u128) {
        self.workspace.see_status(session);
        self.attention.see(session);
    }

    /// What finds a column by its name, while it is open over the window.
    ///
    /// It takes every key meanwhile.
    pub fn finder(&self) -> Option<&ColumnFinder> {
        self.finder.as_ref()
    }

    /// What finds a column by its name, for handing it what the user types.
    pub fn finder_mut(&mut self) -> Option<&mut ColumnFinder> {
        self.finder.as_mut()
    }

    /// Closes what finds a column and focuses the one selected in it, if any.
    pub fn submit_finder(&mut self) {
        let picked = self.finder.take().and_then(|finder| finder.picked());
        if let Some(picked) = picked {
            self.focus_pane(picked);
        }
    }

    /// Closes what finds a column, leaving the focus where it is.
    pub fn dismiss_finder(&mut self) {
        self.finder = None;
    }

    /// Opens a finder over the names the columns have now.
    fn open_finder(&mut self) {
        // The two prompts would otherwise be open at once, with one of them deaf.
        self.dismiss_prompt();
        let panes = self.workspace.strip().items();
        let named = panes.filter_map(|pane| Some((pane.id()?, self.name(pane))));
        let candidates = named
            .zip(1..)
            .map(|((pane, name), number)| Candidate { pane, number, name })
            .collect();
        self.finder = Some(ColumnFinder::over(candidates));
    }

    /// What a column is found by: what the dashboard says of a terminal, and the title and the address of a page.
    fn name(&self, pane: &Pane<T::Terminal, P::Page>) -> String {
        match pane {
            Pane::Terminal { .. } => {
                let session = pane.session();
                let status = session.and_then(|session| self.workspace.status(session));
                let directory = session.and_then(|session| self.workspace.label(session));
                terminal_headline(status.as_ref(), directory.map(String::as_str))
            }
            Pane::Page { view, .. } => {
                let title = view.title().and_then(|title| display_text::line(&title));
                let parts: Vec<String> = title
                    .into_iter()
                    .chain(view.url().map(String::from))
                    .collect();
                if parts.is_empty() {
                    "page".to_owned()
                } else {
                    parts.join(" · ")
                }
            }
            Pane::Dashboard => "dashboard".to_owned(),
        }
    }

    /// Does what a key press asks of the open finder.
    ///
    /// The UI edits the text from the same key events, and submits it on Enter so that all typed before counts.
    fn press_in_finder(&mut self, chord: Option<Chord<'_>>, stroke: &KeyStroke) {
        let action = chord.and_then(|chord| self.settings.keys.strip.action(chord));
        if stroke.input.key == Key::Escape || action == Some(StripAction::FindColumn) {
            self.dismiss_finder();
        } else if let (Some(finder), Some(chord)) = (&mut self.finder, chord) {
            finder.key(chord);
        }
    }

    /// Keeps up with where the focus is, after anything that may have moved it.
    fn follow_focus(&mut self) {
        self.dismiss_overlays_off_focus();
        let strip = self.workspace.strip();
        if let Some(focused) = strip.focused() {
            self.trail.visit(focused.id());
        }
        self.trail
            .retain(|column| strip.items().any(|pane| pane.id() == *column));
    }

    /// Closes what is open over every pane but the focused one, as a prompt, hints or copy mode belong to the pane being worked on.
    fn dismiss_overlays_off_focus(&mut self) {
        for pane in self.workspace.unfocused_mut() {
            match pane {
                Pane::Page { control, .. } => control.dismiss(),
                Pane::Terminal { control, .. } => control.leave(),
                Pane::Dashboard => {}
            }
        }
    }

    /// Whether the app goes on with what the strip holds now.
    fn flow(&self) -> Flow {
        if self.workspace.strip().is_empty() {
            Flow::Quit
        } else {
            Flow::Continue
        }
    }

    fn apply(&mut self, action: StripAction) -> KeyResult<T, P, C> {
        let directory = self.new_shell_directory();
        // Out of the way of what happens among the columns, which it would hide.
        if is_among_columns(action) {
            self.workspace.drop_down_mut().put_away();
        }
        match action {
            StripAction::FocusLeft => self.workspace.strip_mut().focus_left(),
            StripAction::FocusRight => self.workspace.strip_mut().focus_right(),
            StripAction::MoveLeft => self.workspace.strip_mut().move_left(),
            StripAction::MoveRight => self.workspace.strip_mut().move_right(),
            StripAction::CycleWidth => self.workspace.strip_mut().cycle_width(),
            StripAction::Open => self
                .open_new_terminal(directory)
                .map_err(KeyFailed::Terminal)?,
            StripAction::OpenPage => self
                .open_page(self.settings.home.clone())
                .map_err(KeyFailed::Page)?,
            StripAction::Close => match self.workspace.drop_down().shown_slot() {
                Some(slot) => {
                    self.close_drop_down(slot);
                    if slot == Slot::Editor {
                        self.drop_edit();
                    }
                }
                None => return Ok(self.close_focused()),
            },
            StripAction::FontSize(change) => self.change_font_size(change),
            StripAction::FocusNumber(number) => self.focus_number(number),
            StripAction::FocusDashboard => self.focus_dashboard(),
            StripAction::FocusPrevious => {
                if let Some(&previous) = self.trail.previous() {
                    self.workspace.focus_where(|pane| pane.id() == previous);
                }
            }
            StripAction::FindColumn => self.open_finder(),
            StripAction::BringBack => return self.bring_back(),
            StripAction::DropDown => self.toggle_drop_down().map_err(KeyFailed::Terminal)?,
        }
        Ok(Flow::Continue)
    }

    /// Focuses the column numbered `number`, staying put when there are fewer.
    fn focus_number(&mut self, number: ColumnNumber) {
        let numbered = self
            .workspace
            .strip()
            .items()
            .enumerate()
            .filter(|(_, pane)| pane.id().is_some())
            .nth(number.index());
        if let Some((index, _)) = numbered {
            self.workspace.strip_mut().focus(index);
        }
    }

    fn change_font_size(&mut self, change: FontSizeChange) {
        let font_size = self.font_size.changed(change);
        if font_size == self.font_size {
            return;
        }
        self.font_size = font_size;
        for pane in self.workspace.panes_mut() {
            if let Pane::Terminal { view, control, .. } = pane {
                view.set_font_size(font_size);
                // Left, as the picture copy mode points into went with the old size.
                control.leave();
            }
        }
    }

    /// Opens a terminal on a new session whose shell starts where the shell of the focused terminal is.
    fn open_new_terminal(&mut self, cwd: Option<PathBuf>) -> Result<(), T::Error> {
        let terminal = self.terminal(Start::Create { cwd })?;
        self.workspace.strip_mut().open(terminal);
        Ok(())
    }

    /// Where a new shell starts: the directory the focused terminal is in, or the home directory.
    fn new_shell_directory(&self) -> Option<PathBuf> {
        // Home rather than no directory, because a shell given none starts where the daemon runs, and that was seen to be `/`.
        self.workspace
            .focused()
            .and_then(|pane| self.directory(pane))
            .or_else(|| self.here.home.clone())
    }

    /// The directory the terminal in `pane` is in, as far as it is known.
    fn directory(&self, pane: &PaneOf<T, P>) -> Option<PathBuf> {
        let Pane::Terminal { origin, .. } = pane else {
            return None;
        };
        let session = pane.session();
        session
            .and_then(|session| self.workspace.local_directory(session))
            .map(Path::to_path_buf)
            .or_else(|| origin.directory.clone())
    }

    /// Keeps the directory `session` reported with the terminal that shows it, for when the session is gone.
    fn remember_directory(&mut self, session: u128) {
        let Some(directory) = self.workspace.local_directory(session) else {
            return;
        };
        let directory = directory.to_path_buf();
        let showing = |pane: &&mut PaneOf<T, P>| pane.session() == Some(session);
        if let Some(Pane::Terminal { origin, .. }) =
            self.workspace.panes_mut().find(showing)
            // A command runs again where it was started, wherever it went from there.
            && origin.command.is_none()
        {
            origin.directory = Some(directory);
        }
    }

    /// Gives the focused terminal a session `in_place` of the one it lost, in the same directory.
    fn reopen_focused(&mut self, in_place: InPlace) -> Result<(), T::Error> {
        let cwd = self.new_shell_directory();
        let Some(Pane::Terminal {
            id,
            view,
            control,
            origin,
        }) = self.workspace.focused_mut()
        else {
            return Ok(());
        };
        let session = view.session().or(origin.session);
        let may_go_on = control.lost().is_some_and(|lost| lost.may_go_on);
        let command = origin.cut_off(control).cloned();
        let same = in_place == InPlace::Same;
        let start = match (session, command, origin.directory.clone().or(cwd.clone())) {
            (Some(session), _, _) if same && may_go_on => Start::Attach(session),
            (_, Some(command), Some(cwd)) if same => Start::Run { cwd, command },
            _ => Start::Create { cwd },
        };
        let opened = match start {
            // What is known of the session is still so.
            Start::Attach(session) => Origin {
                session: Some(session),
                ..origin.clone()
            },
            _ => Origin::of(&start),
        };
        **view = self.terminals.open(*id, start, self.font_size)?;
        **control = TerminalControl::default();
        *origin = opened;
        Ok(())
    }

    /// A terminal whose session starts as `start` says, in no column yet.
    fn terminal(&mut self, start: Start) -> Result<PaneOf<T, P>, T::Error> {
        let origin = Origin::of(&start);
        let id = self.ids.allocate();
        Ok(Pane::Terminal {
            id,
            view: Box::new(self.terminals.open(id, start, self.font_size)?),
            control: Box::default(),
            origin,
        })
    }

    fn close_focused(&mut self) -> Flow {
        match self.workspace.close_request(Pane::facts) {
            CloseRequest::Quit => Flow::Quit,
            CloseRequest::Keep => Flow::Continue,
            CloseRequest::Close => {
                self.close_for_a_while(self.workspace.strip().focused_index());
                self.flow()
            }
        }
    }

    /// Closes the column at `index` so that it can be brought back for as long as the settings say.
    fn close_for_a_while(&mut self, index: usize) {
        let place = Place::of(index, self.workspace.strip(), Pane::id);
        let Some(pane) = self.workspace.strip_mut().close(index) else {
            return;
        };
        let content = if self.settings.bring_back_within.is_zero() {
            None
        } else {
            self.saved_unless_lost(&pane)
        };
        match (pane, &content) {
            // Dropped alone, which leaves the session running.
            (Pane::Terminal { .. }, Some(_)) => {}
            (pane, _) => self.release(pane),
        }
        if let (Some(content), Some(place)) = (content, place) {
            self.closed.keep(ClosedColumn { content, place });
        }
    }

    /// Opens the column closed last again where it was, if it can still be brought back.
    fn bring_back(&mut self) -> KeyResult<T, P, C> {
        let Some(closed) = self.closed.take_last() else {
            return Ok(Flow::Continue);
        };
        let ClosedColumn { content, place } = closed.clone();
        let opened = match content {
            SavedPane::Terminal(terminal) => {
                self.attach_again(terminal).map_err(KeyFailed::Terminal)
            }
            SavedPane::Page(url) => self.load_again(url).map_err(KeyFailed::Page),
            SavedPane::Dashboard => Ok(Pane::Dashboard),
        };
        // Kept for another try, for as long again as at first.
        let item = opened.inspect_err(|_| self.closed.keep(closed))?;
        let strip = self.workspace.strip_mut();
        let column = Column {
            item,
            width: place.width,
        };
        let index = strip.insert(place.index_in(strip, Pane::id), column);
        strip.focus(index);
        Ok(Flow::Continue)
    }

    /// Shows the session of `saved` again.
    // Under a new name rather than its old one, as events of the terminal that showed it before may still be on their way.
    fn attach_again(&mut self, saved: SavedTerminal) -> Result<PaneOf<T, P>, T::Error> {
        let mut terminal = self.terminal(Start::Attach(saved.session))?;
        if let Pane::Terminal { origin, .. } = &mut terminal {
            origin.command = saved.command;
            origin.directory = saved.directory;
        }
        Ok(terminal)
    }

    /// Loads the page at `url` anew.
    fn load_again(&mut self, url: Url) -> Result<PaneOf<T, P>, P::Error> {
        let id = self.ids.allocate();
        Ok(Pane::Page {
            id,
            view: Box::new(self.pages.open(id, url)?),
            control: PageControl::default(),
            asked_by: None,
        })
    }

    /// What it takes to bring `pane` back once it is closed, or `None` when closing it takes nothing away.
    fn saved_unless_lost(&self, pane: &PaneOf<T, P>) -> Option<SavedPane> {
        match pane {
            // One that lost its session has nothing left that closing it would take away.
            Pane::Terminal { control, .. } if control.lost().is_some() => None,
            _ => self.saved(pane),
        }
    }

    /// What it takes to show `pane` again, or `None` while that is not known yet and once there is nothing to show.
    fn saved(&self, pane: &PaneOf<T, P>) -> Option<SavedPane> {
        match pane {
            Pane::Terminal { .. } => self.saved_terminal(pane).map(SavedPane::Terminal),
            Pane::Page { view, .. } => view.url().map(SavedPane::Page),
            Pane::Dashboard => Some(SavedPane::Dashboard),
        }
    }

    /// What it takes to show the terminal in `pane` again, or `None` as for [`Self::saved`] and for any other pane.
    fn saved_terminal(&self, pane: &PaneOf<T, P>) -> Option<SavedTerminal> {
        let Pane::Terminal { origin, .. } = pane else {
            return None;
        };
        if origin.ended {
            return None;
        }
        Some(SavedTerminal {
            session: pane.session()?,
            command: origin.command.clone(),
            directory: match origin.command {
                // It runs again where it was started, wherever it went from there.
                Some(_) => origin.directory.clone(),
                None => self.directory(pane),
            },
        })
    }

    /// Hands the content of a closed column back to the adapter that opened it.
    fn release(&mut self, closed: Pane<T::Terminal, P::Page>) {
        match closed {
            // A lost session is left alone: it is gone already, or another window may have taken it over.
            Pane::Terminal { ref control, .. } if control.lost().is_some() => {}
            Pane::Terminal { .. } if let Some(session) = closed.session() => {
                self.terminals.destroy(session);
            }
            Pane::Terminal { view, .. } => self.terminals.destroy_once_known(*view),
            Pane::Page { view, .. } => self.pages.close(*view),
            Pane::Dashboard => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::Duration;

    use super::*;
    use crate::app::fake_clipboard::{ClipboardLog, FakeClipboard, Unreachable};
    use crate::app::fake_default_browser::FakeDefaultBrowser;
    use crate::app::fake_editor::{EditorLog, FakeEditor, draft};
    use crate::app::fake_notifier::FakeNotifier;
    use crate::app::fake_page::{Call, FakePages, NoPage, PageLog, PageState, rect, release};
    use crate::app::fake_strip_store::{FakeStripStore, StoreLog, left_behind};
    use crate::app::page_control::Overlay;
    use crate::app::workspace::APP_TITLE;
    use crate::app::workspace::RowContent;
    use crate::domain::geometry::Point;
    use crate::domain::key_input::KeyInput;
    use crate::domain::key_stroke::{Code, KeyCode};
    use crate::domain::links::Link;
    use crate::domain::mouse_report::MouseReport;
    use crate::domain::parked_sessions::tests::listed;
    use crate::domain::program_status::{Record, State};
    use crate::domain::screen_text::ScreenText;
    use crate::domain::screen_text::tests::{hard, screen};
    use crate::domain::scroll::PromptJump;
    use crate::domain::settings::KeyPlace;
    use crate::domain::strip::Width;
    use crate::domain::strip_keys::Modifiers;
    use crate::domain::working_dir::CwdChange;
    use crate::port::column_request::Reply;
    use crate::port::notifier::Notification;
    use crate::port::pages::{ClickablesRequest, Scroll};
    use crate::port::strip_store::Recalled;
    use crate::port::terminals::{Command, History, Lost, Modes, PagerKey, PasteTooLong};

    /// What the fake terminals were asked to do, shared with the test that drives the app.
    #[derive(Default)]
    struct Log {
        opened: Vec<(PaneId, Start)>,
        /// One per opened terminal, set by the test once the daemon has answered for it.
        sessions: Vec<Rc<Cell<Option<u128>>>>,
        /// One per opened terminal, in logical pixels.
        font_sizes: Vec<Rc<Cell<f32>>>,
        destroyed: Vec<u128>,
        /// The names the terminals had whose sessions are to end though nobody knows them yet.
        destroyed_once_known: Vec<Rc<Cell<Option<u128>>>>,
        keys: Vec<KeyInput>,
        pasted: Vec<String>,
        scrolled: Vec<Scroll>,
        history: Option<History>,
        refuse_next_open: bool,
        /// What every terminal has on screen when its snapshot is taken.
        screen: ScreenText,
    }

    struct FakeTerminal {
        session: Rc<Cell<Option<u128>>>,
        font_size: Rc<Cell<f32>>,
        log: Rc<RefCell<Log>>,
    }

    impl Terminal for FakeTerminal {
        fn session(&self) -> Option<u128> {
            self.session.get()
        }

        fn key(&self, stroke: &KeyStroke) {
            self.log.borrow_mut().keys.push(stroke.input.clone());
        }

        fn paste(&self, text: String) -> Result<(), PasteTooLong> {
            self.log.borrow_mut().pasted.push(text);
            Ok(())
        }

        fn scroll(&self, scroll: Scroll) {
            self.log.borrow_mut().scrolled.push(scroll);
        }

        fn modes(&self) -> Modes {
            Modes::default()
        }

        fn press_pager_key(&self, _: PagerKey, _: u32) {}

        fn report_mouse(&self, _: MouseReport) {}

        fn scroll_lines(&self, _lines: i32) {}

        fn jump_to_prompt(&self, _jump: PromptJump) {}

        fn snapshot(&mut self) -> ScreenText {
            self.log.borrow().screen.clone()
        }

        fn marked_links(&self) -> Vec<Link> {
            Vec::new()
        }

        fn read_history(&self) {}

        fn take_history(&mut self) -> Option<History> {
            self.log.borrow_mut().history.take()
        }

        fn set_font_size(&mut self, font_size: FontSize) {
            self.font_size.set(font_size.logical_px());
        }
    }

    struct FakeTerminals(Rc<RefCell<Log>>);

    #[derive(Debug, PartialEq, Eq)]
    struct Refused;

    impl fmt::Display for Refused {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("refused")
        }
    }

    impl Terminals for FakeTerminals {
        type Terminal = FakeTerminal;
        type Error = Refused;

        fn open(
            &mut self,
            pane: PaneId,
            start: Start,
            font_size: FontSize,
        ) -> Result<FakeTerminal, Refused> {
            let mut log = self.0.borrow_mut();
            if std::mem::take(&mut log.refuse_next_open) {
                return Err(Refused);
            }
            let session = Rc::new(Cell::new(None));
            log.opened.push((pane, start));
            log.sessions.push(Rc::clone(&session));
            let font_size = Rc::new(Cell::new(font_size.logical_px()));
            log.font_sizes.push(Rc::clone(&font_size));
            Ok(FakeTerminal {
                session,
                font_size,
                log: Rc::clone(&self.0),
            })
        }

        fn destroy(&mut self, session: u128) {
            self.0.borrow_mut().destroyed.push(session);
        }

        fn destroy_once_known(&mut self, terminal: FakeTerminal) {
            let mut log = self.0.borrow_mut();
            log.destroyed_once_known.push(terminal.session);
        }
    }

    fn here() -> Locality {
        Locality {
            home: Some(PathBuf::from("/home/me")),
            host: "box".to_owned(),
        }
    }

    type App = StripApp<FakeTerminals, FakePages, FakeClipboard>;

    fn desktop() -> Desktop {
        Desktop {
            browser: Box::new(FakeDefaultBrowser::default()),
            notifier: Box::new(FakeNotifier::default()),
            editor: Box::new(FakeEditor::default()),
        }
    }

    fn home() -> Url {
        Url::parse("https://example.test/").unwrap()
    }

    fn settings() -> Settings {
        Settings {
            home: home(),
            font_size: FontSize::new(14.0),
            // So that closing a column ends what it showed at once, unless a test is about bringing it back.
            bring_back_within: Duration::ZERO,
            ..Settings::default()
        }
    }

    fn app_with(parked: &[u128]) -> (App, Rc<RefCell<Log>>) {
        let (app, log, _) = app_with_pages(parked);
        (app, log)
    }

    fn app_with_pages(parked: &[u128]) -> (App, Rc<RefCell<Log>>, Rc<RefCell<PageLog>>) {
        let (app, log, pages, _) = app_with_clipboard(parked);
        (app, log, pages)
    }

    type Shared<T> = Rc<RefCell<T>>;

    fn app_with_clipboard(
        parked: &[u128],
    ) -> (App, Shared<Log>, Shared<PageLog>, Shared<ClipboardLog>) {
        let log = Rc::new(RefCell::new(Log::default()));
        let pages = Rc::new(RefCell::new(PageLog::default()));
        let clipboard = Rc::new(RefCell::new(ClipboardLog::default()));
        let (app, _) = StripApp::start(
            FakeTerminals(Rc::clone(&log)),
            FakePages(Rc::clone(&pages)),
            FakeClipboard(Rc::clone(&clipboard)),
            desktop(),
            settings(),
            here(),
            left_behind(parked),
        )
        .unwrap_or_else(|_| panic!("the fake opens every terminal"));
        (app, log, pages, clipboard)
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

    const ALT_SHIFT: Modifiers = Modifiers { shift: true, ..ALT };

    const CMD: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: false,
        platform: true,
        function: false,
    };

    const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..CMD };

    fn typed(text: &str) -> KeyInput {
        KeyInput {
            key: Key::Character(text.to_owned()),
            text: Some(text.to_owned()),
            modifiers: Modifiers::default(),
        }
    }

    /// The press of `input` on some physical key.
    fn stroke(input: KeyInput) -> KeyStroke {
        KeyStroke {
            input,
            code: KeyCode(1),
            position: Code::Unidentified,
            pressed: true,
            repeat: false,
        }
    }

    /// Presses `key` with `modifiers`, as a key that both names a chord and types its text.
    fn press(app: &mut App, modifiers: Modifiers, key: &str) -> Flow {
        let input = KeyInput {
            modifiers,
            ..typed(key)
        };
        app.key(Some(chord(modifiers, key)), &stroke(input))
            .unwrap_or_else(|_| panic!("no terminal is opened by {key}"))
    }

    fn focus_dashboard(app: &mut App) {
        while app.strip().focused_index() > 0 {
            press(app, ALT, "h");
        }
    }

    fn unavailable(app: &mut App) -> Option<String> {
        app.panes_mut().1.unavailable().map(str::to_owned)
    }

    fn create_in(directory: &str) -> Start {
        Start::Create {
            cwd: Some(PathBuf::from(directory)),
        }
    }

    /// The start of the terminal opened last.
    fn last_start(log: &RefCell<Log>) -> Option<Start> {
        starts(log).pop()
    }

    fn report_cwd(app: &mut App, log: &RefCell<Log>, cwd: &str) {
        log.borrow().sessions[0].set(Some(4));
        app.handle(AppEvent::Cwd(CwdChange {
            session: 4,
            cwd: Some(cwd.to_owned()),
        }));
    }

    fn starts(log: &RefCell<Log>) -> Vec<Start> {
        log.borrow()
            .opened
            .iter()
            .map(|(_, start)| start.clone())
            .collect()
    }

    #[test]
    fn with_no_parked_session_one_new_terminal_opens_beside_the_dashboard() {
        let (app, log) = app_with(&[]);
        assert_eq!(app.strip().len(), 2);
        assert_eq!(starts(&log), vec![create_in("/home/me")]);
    }

    #[test]
    fn parked_sessions_are_attached_in_order() {
        let (app, log) = app_with(&[7, 9]);
        assert_eq!(app.strip().len(), 3);
        assert_eq!(starts(&log), vec![Start::Attach(7), Start::Attach(9)]);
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
        assert_eq!(log.borrow().destroyed, vec![3]);
        assert_eq!(app.strip().len(), 1);
        assert_eq!(press(&mut app, CMD, "w"), Flow::Quit);
    }

    #[test]
    fn closing_a_terminal_the_daemon_has_not_answered_for_ends_its_session_later() {
        let (mut app, log) = app_with(&[]);
        press(&mut app, CMD, "w");
        press(&mut app, ALT, "t");
        press(&mut app, CMD, "w");
        let log = log.borrow();
        assert!(log.destroyed.is_empty());
        let [column, over_the_columns] = &log.destroyed_once_known[..] else {
            panic!("{} sessions end later", log.destroyed_once_known.len());
        };
        assert!(Rc::ptr_eq(column, &log.sessions[0]));
        assert!(Rc::ptr_eq(over_the_columns, &log.sessions[1]));
    }

    fn end_session(app: &mut App, pane: PaneId, end: SessionEnd) -> Flow {
        app.handle(AppEvent::SessionEnded { pane, end })
    }

    fn lost(may_go_on: bool) -> SessionEnd {
        SessionEnd::Lost(Lost {
            reason: "why".to_owned(),
            may_go_on,
        })
    }

    #[test]
    fn a_shell_that_exits_destroys_its_terminal_and_closes_its_column() {
        let (mut app, log) = app_with(&[7, 9]);
        log.borrow().sessions[0].set(Some(7));
        let (pane, _) = log.borrow().opened[0];
        let flow = end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(flow, Flow::Continue);
        assert_eq!(log.borrow().destroyed, vec![7]);
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn the_last_shell_exiting_leaves_the_dashboard_and_the_app_running() {
        let (mut app, log) = app_with(&[]);
        let (pane, _) = log.borrow().opened[0];
        let flow = end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(flow, Flow::Continue);
        assert_eq!(app.strip().len(), 1);
        assert!(matches!(app.strip().focused(), Some(Pane::Dashboard)));
    }

    #[test]
    fn the_end_of_a_session_whose_column_is_already_gone_changes_nothing() {
        for end in [SessionEnd::Exited { failed: false }, lost(true)] {
            let (mut app, log) = app_with(&[]);
            log.borrow().sessions[0].set(Some(3));
            let (pane, _) = log.borrow().opened[0];
            press(&mut app, CMD, "w");
            assert_eq!(end_session(&mut app, pane, end), Flow::Continue);
            assert_eq!(log.borrow().destroyed.len(), 1);
            assert_eq!(app.strip().len(), 1);
        }
    }

    #[test]
    fn a_lost_session_keeps_its_column_and_closing_that_leaves_the_session_alone() {
        let (mut app, log) = app_with(&[7]);
        log.borrow().sessions[0].set(Some(7));
        let (pane, _) = log.borrow().opened[0];
        end_session(&mut app, pane, lost(true));
        assert_eq!(app.strip().len(), 2);
        press(&mut app, CMD, "w");
        assert_eq!(app.strip().len(), 1);
        assert!(log.borrow().destroyed.is_empty());
    }

    fn press_enter(app: &mut App) {
        let enter = KeyInput {
            key: Key::Enter,
            text: Some("\r".to_owned()),
            modifiers: Modifiers::default(),
        };
        let pressed = app.key(Some(chord(Modifiers::default(), "enter")), &stroke(enter));
        assert!(pressed.is_ok());
    }

    #[test]
    fn enter_on_a_terminal_cut_off_from_its_session_attaches_to_it_again_in_place() {
        let (mut app, log) = app_with(&[7, 9]);
        log.borrow().sessions[1].set(Some(9));
        let (pane, _) = log.borrow().opened[1];
        end_session(&mut app, pane, lost(true));
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[2], (pane, Start::Attach(9)));
        assert_eq!(app.strip().len(), 3);
        press(&mut app, Modifiers::default(), "a");
        assert_eq!(log.borrow().keys, vec![typed("a")]);
    }

    #[test]
    fn enter_on_a_terminal_whose_session_is_gone_starts_a_new_shell_where_the_old_one_was() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file:///srv/work");
        let (pane, _) = log.borrow().opened[0];
        end_session(&mut app, pane, lost(false));
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[1], (pane, create_in("/srv/work")));
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn a_new_shell_starts_where_the_old_one_was_seen_last_though_the_daemon_forgot_it() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file:///srv/work");
        let (pane, _) = log.borrow().opened[0];
        let session = log.borrow().sessions[0].get().unwrap();
        app.handle(AppEvent::Cwd(CwdChange { session, cwd: None }));
        end_session(&mut app, pane, lost(false));
        press_enter(&mut app);
        assert_eq!(last_start(&log), Some(create_in("/srv/work")));
    }

    fn press_escape(app: &mut App) {
        let escape = KeyInput {
            key: Key::Escape,
            text: None,
            modifiers: Modifiers::default(),
        };
        app.key(Some(chord(Modifiers::default(), "escape")), &stroke(escape))
            .unwrap();
    }

    /// What the user is told over the focused terminal.
    fn told(app: &App) -> Option<String> {
        match app.strip().focused() {
            Some(Pane::Terminal {
                control, origin, ..
            }) => origin.notice(control),
            _ => None,
        }
    }

    /// An app whose focused terminal runs a command as session 5, with the name of its pane.
    fn app_running_a_command() -> (App, Shared<Log>, PaneId) {
        let (mut app, log) = app_with(&[4]);
        ask(&mut app, 4, Wanted::Terminal(run_make()));
        log.borrow().sessions[1].set(Some(5));
        press(&mut app, ALT, "l");
        let (pane, _) = log.borrow().opened[1];
        (app, log, pane)
    }

    #[test]
    fn enter_on_a_command_that_was_cut_off_runs_it_again_where_it_was_started() {
        let (mut app, log, pane) = app_running_a_command();
        app.handle(AppEvent::Cwd(CwdChange {
            session: 5,
            cwd: Some("file:///tmp".to_owned()),
        }));
        end_session(&mut app, pane, lost(false));
        assert_eq!(
            told(&app).as_deref(),
            Some("the session is gone: why · Enter runs make again · Escape starts a new shell")
        );
        press(&mut app, Modifiers::default(), "x");
        assert_eq!(log.borrow().opened.len(), 2);
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[2], (pane, run_make()));
        assert_eq!(told(&app), None);
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn escape_on_a_command_that_was_cut_off_starts_a_shell_instead() {
        let (mut app, log, pane) = app_running_a_command();
        end_session(&mut app, pane, lost(false));
        press_escape(&mut app);
        assert_eq!(log.borrow().opened[2], (pane, create_in("/srv")));
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn escape_does_nothing_to_a_shell_that_is_gone_or_a_command_that_may_go_on() {
        let (mut app, log) = app_with(&[4]);
        let (shell, _) = log.borrow().opened[0];
        end_session(&mut app, shell, lost(false));
        press_escape(&mut app);
        assert_eq!(log.borrow().opened.len(), 1);
        let (mut app, log, command) = app_running_a_command();
        end_session(&mut app, command, lost(true));
        press_escape(&mut app);
        assert_eq!(log.borrow().opened.len(), 2);
    }

    #[test]
    fn a_command_attached_to_again_keeps_its_column_when_it_ends() {
        let (mut app, log, pane) = app_running_a_command();
        end_session(&mut app, pane, lost(true));
        press_enter(&mut app);
        assert_eq!(last_start(&log), Some(Start::Attach(5)));
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn a_terminal_that_cannot_be_reopened_stays_lost() {
        let (mut app, log) = app_with(&[]);
        let (pane, _) = log.borrow().opened[0];
        end_session(&mut app, pane, lost(false));
        log.borrow_mut().refuse_next_open = true;
        let enter = KeyInput {
            key: Key::Enter,
            text: None,
            modifiers: Modifiers::default(),
        };
        assert_eq!(
            app.key(None, &stroke(enter)).err(),
            Some(KeyFailed::Terminal(Refused))
        );
        press_enter(&mut app);
        assert_eq!(log.borrow().opened.len(), 2);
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
        assert_eq!(
            app.key(Some(chord(ALT, "c")), &stroke(input)).err(),
            Some(KeyFailed::Terminal(Refused))
        );
        assert_eq!(app.strip().len(), 2);
        assert_eq!(press(&mut app, ALT, "c"), Flow::Continue);
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn a_failed_key_press_says_what_failed_and_why() {
        type Failed = KeyFailed<&'static str, &'static str, &'static str>;
        for (failed, said) in [
            (
                Failed::Terminal("no font"),
                "the terminal could not be opened: no font",
            ),
            (Failed::Page("no GL"), "the page could not be opened: no GL"),
            (
                Failed::Clipboard("in use"),
                "the clipboard could not be used: in use",
            ),
            (
                Failed::PasteTooLong,
                "the text on the clipboard is too long to paste",
            ),
        ] {
            assert_eq!(failed.to_string(), said);
        }
    }

    #[test]
    fn the_next_key_takes_the_notice_away_and_still_does_what_it_does() {
        let (mut app, log) = app_with(&[]);
        app.notice_mut().tell("it broke", Instant::now());
        let alt = KeyInput {
            key: Key::Alt,
            text: None,
            modifiers: ALT,
        };
        assert_eq!(app.key(None, &stroke(alt.clone())), Ok(Flow::Continue));
        assert_eq!(app.notice().text(), Some("it broke"));
        press(&mut app, Modifiers::default(), "a");
        assert_eq!(app.notice().text(), None);
        assert_eq!(log.borrow().keys, vec![alt, typed("a")]);
    }

    #[test]
    fn a_terminal_that_fails_to_open_at_start_fails_the_start() {
        let log = Rc::new(RefCell::new(Log {
            refuse_next_open: true,
            ..Log::default()
        }));
        let pages = Rc::new(RefCell::new(PageLog::default()));
        let started = StripApp::start(
            FakeTerminals(log),
            FakePages(pages),
            FakeClipboard(Rc::default()),
            desktop(),
            settings(),
            here(),
            left_behind(&[]),
        );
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
    fn a_strip_chord_the_user_gave_back_goes_to_the_focused_terminal() {
        let (mut app, log) = app_with(&[]);
        let keys = &mut app.settings.keys;
        keys.set(KeyPlace::Strip, "alt+b", "unbind").unwrap();
        press(&mut app, ALT, "b");
        assert_eq!(app.strip().len(), 2);
        let alt_b = KeyInput {
            modifiers: ALT,
            ..typed("b")
        };
        assert_eq!(log.borrow().keys, vec![alt_b]);
    }

    /// Reports `state` for the session of the terminal opened first.
    fn report_status(app: &mut App, log: &RefCell<Log>, state: &str) {
        log.borrow().sessions[0].set(Some(4));
        app.handle(AppEvent::Status(StatusEvent::Changed {
            session: 4,
            records: vec![root_record(state)],
        }));
    }

    fn root_record(state: &str) -> Record {
        Record {
            id: String::new(),
            state: state.to_owned(),
            kind: None,
            progress: None,
            app: None,
            title: None,
            msg: None,
        }
    }

    /// The state the dashboard shows for the terminal opened first.
    fn shown_state(app: &mut App) -> Option<State> {
        app.list_columns_on_the_dashboard();
        let RowContent::Terminal { status, .. } = &app.panes_mut().1.rows()[0].content;
        status.as_ref().map(|status| status.state)
    }

    #[test]
    fn a_key_typed_into_a_terminal_takes_what_it_finished_off_the_dashboard() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        assert_eq!(shown_state(&mut app), Some(State::Done));
        press(&mut app, Modifiers::default(), "a");
        assert_eq!(shown_state(&mut app), None);
    }

    #[test]
    fn a_modifier_pressed_alone_leaves_what_a_terminal_finished_on_the_dashboard() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        let alt = KeyInput {
            key: Key::Alt,
            text: None,
            modifiers: ALT,
        };
        app.key(None, &stroke(alt))
            .unwrap_or_else(|_| panic!("a modifier opens nothing"));
        assert_eq!(shown_state(&mut app), Some(State::Done));
    }

    #[test]
    fn passing_over_a_terminal_leaves_what_it_finished_on_the_dashboard() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        press(&mut app, ALT, "h");
        press(&mut app, ALT, "l");
        assert_eq!(shown_state(&mut app), Some(State::Done));
    }

    /// An app holding the terminals of sessions 4 and 5, the latter focused, with the notifications it raises.
    fn app_that_calls() -> (App, Shared<Vec<Notification>>) {
        let raised = Rc::default();
        let log: Shared<Log> = Rc::default();
        let (app, _) = StripApp::start(
            FakeTerminals(Rc::clone(&log)),
            FakePages(Rc::default()),
            FakeClipboard(Rc::default()),
            Desktop {
                notifier: Box::new(FakeNotifier(Rc::clone(&raised))),
                ..desktop()
            },
            settings(),
            here(),
            left_behind(&[4, 5]),
        )
        .unwrap_or_else(|_| panic!("the fake opens every terminal"));
        for (opened, session) in log.borrow().sessions.iter().zip([4, 5]) {
            opened.set(Some(session));
        }
        (app, raised)
    }

    fn report(app: &mut App, session: u128, state: &str) {
        app.handle(AppEvent::Status(StatusEvent::Changed {
            session,
            records: vec![root_record(state)],
        }));
    }

    #[test]
    fn a_terminal_that_waits_off_focus_calls_with_where_it_is() {
        let (mut app, raised) = app_that_calls();
        app.set_window_focused(true);
        app.handle(AppEvent::Cwd(CwdChange {
            session: 4,
            cwd: Some("file:///home/me/src".to_owned()),
        }));
        report(&mut app, 4, "blocked");
        report(&mut app, 5, "blocked");
        assert_eq!(
            *raised.borrow(),
            vec![Notification {
                title: "A terminal waits for you".to_owned(),
                body: "~/src".to_owned(),
            }]
        );
    }

    #[test]
    fn the_focused_terminal_calls_too_while_the_window_is_not_focused() {
        let (mut app, raised) = app_that_calls();
        app.set_window_focused(true);
        app.set_window_focused(false);
        report(&mut app, 5, "blocked");
        assert_eq!(raised.borrow().len(), 1);
    }

    #[test]
    fn a_terminal_calls_again_once_the_user_typed_into_it() {
        let (mut app, raised) = app_that_calls();
        report(&mut app, 5, "blocked");
        report(&mut app, 5, "working");
        report(&mut app, 5, "blocked");
        assert_eq!(raised.borrow().len(), 1);
        press(&mut app, Modifiers::default(), "y");
        report(&mut app, 5, "blocked");
        assert_eq!(raised.borrow().len(), 2);
    }

    #[test]
    fn a_session_without_a_column_calls_nobody() {
        let (mut app, raised) = app_that_calls();
        report(&mut app, 6, "blocked");
        assert!(raised.borrow().is_empty());
    }

    #[test]
    fn what_sessions_held_before_the_status_feed_started_calls_nobody() {
        let (mut app, raised) = app_that_calls();
        app.handle(AppEvent::Status(StatusEvent::Available {
            held: vec![(4, vec![root_record("blocked")])],
        }));
        assert!(raised.borrow().is_empty());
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
        app.handle(AppEvent::Status(StatusEvent::Available { held: vec![] }));
        assert_eq!(unavailable(&mut app), None);
    }

    #[test]
    fn a_result_already_seen_stays_off_the_dashboard_when_the_status_feed_starts_over() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        press(&mut app, Modifiers::default(), "a");
        app.handle(AppEvent::Status(StatusEvent::Available {
            held: vec![(4, vec![root_record("done")])],
        }));
        assert_eq!(shown_state(&mut app), None);
        report_status(&mut app, &log, "done");
        assert_eq!(shown_state(&mut app), Some(State::Done));
    }

    #[test]
    fn what_a_session_reported_before_the_status_feed_started_is_shown() {
        let (mut app, log) = app_with(&[4]);
        log.borrow().sessions[0].set(Some(4));
        app.handle(AppEvent::Status(StatusEvent::Available {
            held: vec![(4, vec![root_record("working")])],
        }));
        assert_eq!(shown_state(&mut app), Some(State::Working));
    }

    #[test]
    fn a_status_the_daemon_no_longer_holds_is_dropped_when_the_feed_starts_over() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "working");
        app.handle(AppEvent::Status(StatusEvent::Available { held: vec![] }));
        assert_eq!(shown_state(&mut app), None);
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

    fn open_page(app: &mut App) {
        assert_eq!(press(app, ALT, "b"), Flow::Continue);
    }

    #[test]
    fn a_new_terminal_starts_in_the_directory_the_focused_one_reported() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file://box/srv/my%20notes");
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/srv/my notes")));
    }

    #[test]
    fn a_new_terminal_starts_in_the_directory_of_the_one_over_the_columns() {
        let (mut app, log) = app_with_drop_down();
        app.handle(AppEvent::Cwd(CwdChange {
            session: 7,
            cwd: Some("file:///srv/over".to_owned()),
        }));
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/srv/over")));
    }

    #[test]
    fn a_new_terminal_starts_at_home_when_the_focused_one_reported_no_directory() {
        let (mut app, log) = app_with(&[]);
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/home/me")));
    }

    #[test]
    fn a_new_terminal_starts_at_home_when_the_focused_one_is_on_another_host() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file://far/srv");
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/home/me")));
    }

    #[test]
    fn a_new_terminal_opened_from_the_dashboard_starts_at_home() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file://box/srv");
        focus_dashboard(&mut app);
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/home/me")));
    }

    #[test]
    fn a_new_terminal_opened_from_a_page_starts_at_home() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file://box/srv");
        open_page(&mut app);
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/home/me")));
    }

    #[test]
    fn with_no_home_known_a_new_terminal_names_no_directory() {
        let log = Rc::new(RefCell::new(Log::default()));
        let pages = Rc::new(RefCell::new(PageLog::default()));
        let here = Locality {
            home: None,
            ..here()
        };
        let started = StripApp::start(
            FakeTerminals(Rc::clone(&log)),
            FakePages(pages),
            FakeClipboard(Rc::default()),
            desktop(),
            settings(),
            here,
            left_behind(&[]),
        );
        assert!(started.is_ok());
        assert_eq!(last_start(&log), Some(Start::Create { cwd: None }));
    }

    fn page_states(pages: &RefCell<PageLog>) -> Vec<Rc<PageState>> {
        pages.borrow().states.clone()
    }

    #[test]
    fn alt_b_opens_the_home_page_beside_the_focused_column() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        assert_eq!(app.strip().len(), 3);
        assert_eq!(app.strip().focused_index(), 2);
        assert!(matches!(app.strip().focused(), Some(Pane::Page { .. })));
        let opened: Vec<Url> = pages
            .borrow()
            .opened
            .iter()
            .map(|(_, url)| url.clone())
            .collect();
        assert_eq!(opened, vec![home()]);
    }

    #[test]
    fn cmd_w_on_a_page_hands_it_back_to_be_closed() {
        let (mut app, log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let (pane, _) = pages.borrow().opened[0].clone();
        assert_eq!(press(&mut app, CMD, "w"), Flow::Continue);
        assert_eq!(pages.borrow().closed, vec![pane]);
        assert_eq!(pages.borrow().dropped, vec!["page"]);
        assert!(log.borrow().destroyed.is_empty());
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn a_page_that_fails_to_open_is_reported_and_the_strip_stays_as_it_was() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        pages.borrow_mut().refuse_next_open = true;
        let input = KeyInput {
            modifiers: ALT,
            ..typed("b")
        };
        assert_eq!(
            app.key(Some(chord(ALT, "b")), &stroke(input)).err(),
            Some(KeyFailed::Page(NoPage))
        );
        assert_eq!(app.strip().len(), 2);
        assert_eq!(app.strip().focused_index(), 1);
    }

    #[test]
    fn alt_and_a_number_focus_the_column_counted_without_the_dashboard() {
        let (mut app, _log) = app_with(&[1, 2, 3]);
        press(&mut app, ALT, "2");
        assert_eq!(app.strip().focused_index(), 2);
        press(&mut app, ALT, "4");
        assert_eq!(app.strip().focused_index(), 2);
        press(&mut app, ALT, "0");
        assert_eq!(app.strip().focused_index(), 0);
        press(&mut app, ALT_SHIFT, "l");
        press(&mut app, ALT, "1");
        assert_eq!(app.strip().focused_index(), 0);
        press(&mut app, ALT, "0");
        assert_eq!(app.strip().focused_index(), 1);
    }

    #[test]
    fn alt_a_goes_back_to_the_column_before_and_pressed_again_returns() {
        let (mut app, _log) = app_with(&[1, 2, 3]);
        press(&mut app, ALT, "1");
        press(&mut app, ALT, "a");
        assert_eq!(app.strip().focused_index(), 3);
        press(&mut app, ALT, "a");
        assert_eq!(app.strip().focused_index(), 1);
        press(&mut app, ALT, "0");
        press(&mut app, ALT, "a");
        press(&mut app, ALT, "a");
        assert_eq!(app.strip().focused_index(), 0);
    }

    #[test]
    fn alt_a_finds_the_column_before_where_it_was_moved_and_passes_over_a_closed_one() {
        let (mut app, _log) = app_with(&[1, 2, 3]);
        press(&mut app, ALT, "1");
        press(&mut app, ALT_SHIFT, "l");
        press(&mut app, ALT, "3");
        press(&mut app, ALT, "a");
        assert_eq!(app.strip().focused_index(), 2);
        press(&mut app, CMD, "w");
        press(&mut app, ALT, "0");
        press(&mut app, ALT, "a");
        assert_eq!(app.strip().focused_index(), 2);
    }

    #[test]
    fn a_column_focused_by_the_pointer_is_gone_back_from_as_well() {
        let (mut app, log) = app_with(&[1, 2]);
        let (first, _) = log.borrow().opened[0];
        app.focus_pane(first);
        press(&mut app, ALT, "a");
        assert_eq!(app.strip().focused_index(), 2);
    }

    /// What the open finder lists.
    fn found(app: &App) -> Vec<String> {
        let matches = app.finder().expect("no finder is open").matches();
        matches.iter().map(|found| found.name.clone()).collect()
    }

    #[test]
    fn alt_g_lists_the_columns_by_directory_status_title_and_address() {
        let (mut app, log, pages) = app_with_pages(&[1, 2]);
        report_cwd(&mut app, &log, "file://box/home/me/src");
        report_status(&mut app, &log, "working");
        open_page(&mut app);
        let state = Rc::clone(&page_states(&pages)[0]);
        *state.title.borrow_mut() = Some("Servo".to_owned());
        *state.url.borrow_mut() = Some(home());
        press(&mut app, ALT, "g");
        assert_eq!(
            found(&app),
            [
                "working · ~/src",
                "terminal",
                "Servo · https://example.test/"
            ]
        );
    }

    #[test]
    fn the_column_found_is_focused_and_no_key_typed_on_the_way_reaches_a_terminal() {
        let (mut app, log) = app_with(&[1, 2]);
        report_cwd(&mut app, &log, "file://box/srv");
        press(&mut app, ALT, "g");
        press(&mut app, Modifiers::default(), "s");
        press(&mut app, CMD, "w");
        press_enter(&mut app);
        assert!(app.finder().is_some());
        app.finder_mut().unwrap().narrow("srv".to_owned());
        app.submit_finder();
        assert!(app.finder().is_none());
        assert_eq!(app.strip().focused_index(), 1);
        assert_eq!(app.strip().len(), 3);
        assert!(log.borrow().keys.is_empty());
        press(&mut app, ALT, "a");
        assert_eq!(app.strip().focused_index(), 2);
    }

    #[test]
    fn escape_or_alt_g_closes_the_finder_and_leaves_the_focus() {
        let (mut app, log) = app_with(&[1, 2]);
        press(&mut app, ALT, "g");
        let escape = KeyInput {
            key: Key::Escape,
            text: None,
            modifiers: Modifiers::default(),
        };
        app.key(Some(chord(Modifiers::default(), "escape")), &stroke(escape))
            .unwrap();
        assert!(app.finder().is_none());
        press(&mut app, ALT, "g");
        press(&mut app, ALT, "g");
        assert!(app.finder().is_none());
        assert_eq!(app.strip().focused_index(), 2);
        assert!(log.borrow().keys.is_empty());
    }

    #[test]
    fn the_finder_takes_the_place_of_the_prompt_of_a_page() {
        let (mut app, _log, _pages) = app_with_pages(&[]);
        open_page(&mut app);
        press(&mut app, Modifiers::default(), "/");
        press(&mut app, ALT, "g");
        assert!(app.finder().is_some());
        assert_eq!(app.prompt_mut(), None);
    }

    const MINUTE: Duration = Duration::from_secs(60);

    /// An app holding the terminals of `sessions`, the last of them focused, whose closed columns can be brought back for a minute.
    fn app_that_brings_back(sessions: &[u128]) -> (App, Shared<Log>, Shared<PageLog>) {
        let (mut app, log, pages) = app_with_pages(sessions);
        app.settings.bring_back_within = MINUTE;
        for (opened, session) in log.borrow().sessions.iter().zip(sessions) {
            opened.set(Some(*session));
        }
        (app, log, pages)
    }

    /// The sessions of the terminals in their columns, from left to right.
    fn shown_sessions(app: &App) -> Vec<Option<u128>> {
        let terminals = app
            .strip()
            .items()
            .filter(|pane| pane.terminal_id().is_some());
        terminals.map(Pane::session).collect()
    }

    #[test]
    fn a_closed_terminal_ends_once_it_can_no_longer_be_brought_back() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5]);
        let start = Instant::now();
        press(&mut app, CMD, "w");
        assert_eq!(shown_sessions(&app), [Some(4)]);
        app.end_closed(start);
        assert_eq!(app.closed_until(), Some(start + MINUTE));
        app.end_closed(start + MINUTE - Duration::from_secs(1));
        assert!(log.borrow().destroyed.is_empty());
        app.end_closed(start + MINUTE);
        assert_eq!(log.borrow().destroyed, vec![5]);
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(app.strip().len(), 2);
        assert_eq!(app.closed_until(), None);
    }

    #[test]
    fn a_terminal_brought_back_shows_its_session_where_it_was_as_wide_as_it_was() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5, 6]);
        press(&mut app, ALT, "2");
        press(&mut app, ALT, "f");
        press(&mut app, CMD, "w");
        press(&mut app, ALT, "0");
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(last_start(&log), Some(Start::Attach(5)));
        assert_eq!(shown_sessions(&app), [Some(4), Some(5), Some(6)]);
        assert_eq!(app.strip().focused_index(), 2);
        assert_eq!(app.strip().columns()[2].width, Width::TwoThirds);
        app.end_closed(Instant::now() + 2 * MINUTE);
        assert!(log.borrow().destroyed.is_empty());
    }

    #[test]
    fn a_terminal_can_be_closed_before_the_daemon_has_answered_for_it() {
        let (mut app, log) = app_with(&[4]);
        press(&mut app, CMD, "w");
        assert_eq!(log.borrow().destroyed, vec![4]);
    }

    #[test]
    fn columns_come_back_one_by_one_from_the_one_closed_last() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5, 6]);
        press(&mut app, ALT, "1");
        press(&mut app, CMD, "w");
        press(&mut app, CMD, "w");
        for (nth, session) in [(3, 5), (4, 4)] {
            press(&mut app, CMD_SHIFT, "t");
            assert_eq!(last_start(&log), Some(Start::Attach(session)));
            log.borrow().sessions[nth].set(Some(session));
        }
        assert_eq!(shown_sessions(&app), [Some(4), Some(5), Some(6)]);
    }

    #[test]
    fn a_page_comes_back_at_its_address() {
        let (mut app, _log, pages) = app_that_brings_back(&[4]);
        open_page(&mut app);
        let address = Url::parse("https://where.test/now").unwrap();
        *page_states(&pages)[0].url.borrow_mut() = Some(address.clone());
        press(&mut app, CMD, "w");
        assert_eq!(pages.borrow().closed.len(), 1);
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(pages.borrow().opened[1].1, address);
        assert_eq!(app.strip().focused_index(), 2);
    }

    #[test]
    fn what_ends_a_column_that_was_closed_already_does_not_end_the_one_brought_back() {
        let (mut app, log, _pages) = app_that_brings_back(&[4]);
        let (before, _) = log.borrow().opened[0];
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        end_session(&mut app, before, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn a_command_brought_back_keeps_its_column_when_it_ends() {
        let (mut app, log, _pages) = app_that_brings_back(&[4]);
        ask(&mut app, 4, Wanted::Terminal(run_make()));
        log.borrow().sessions[1].set(Some(5));
        press(&mut app, ALT, "2");
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        let (pane, _) = log.borrow().opened[2];
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn a_column_whose_content_ended_by_itself_does_not_come_back() {
        let (mut app, log, pages) = app_that_brings_back(&[4, 5]);
        open_page(&mut app);
        *page_states(&pages)[0].url.borrow_mut() = Some(home());
        let (page, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageClosed { pane: page });
        let (terminal, _) = log.borrow().opened[1];
        end_session(&mut app, terminal, SessionEnd::Exited { failed: false });
        assert_eq!(log.borrow().destroyed, vec![5]);
        let (cut_off, _) = log.borrow().opened[0];
        end_session(&mut app, cut_off, lost(true));
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(app.strip().len(), 1);
    }

    #[test]
    fn a_column_that_cannot_be_brought_back_can_be_tried_again() {
        let (mut app, log, _pages) = app_that_brings_back(&[4]);
        press(&mut app, CMD, "w");
        log.borrow_mut().refuse_next_open = true;
        let input = KeyInput {
            modifiers: CMD_SHIFT,
            ..typed("t")
        };
        assert_eq!(
            app.key(Some(chord(CMD_SHIFT, "t")), &stroke(input)).err(),
            Some(KeyFailed::Terminal(Refused))
        );
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn quitting_ends_what_was_closed_and_leaves_what_is_open() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5]);
        press(&mut app, CMD, "w");
        drop(app.into_terminals());
        assert_eq!(log.borrow().destroyed, vec![5]);
    }

    #[test]
    fn a_closed_terminal_is_off_the_dashboard_and_calls_nobody_until_it_is_back() {
        let (mut app, raised) = app_that_calls();
        app.settings.bring_back_within = MINUTE;
        press(&mut app, CMD, "w");
        report(&mut app, 5, "blocked");
        assert!(raised.borrow().is_empty());
        app.list_columns_on_the_dashboard();
        assert_eq!(app.panes_mut().1.rows().len(), 1);
    }

    /// An app started from what `store` recalls and the `parked` sessions, with what the user is told of it.
    fn app_that_recalls(
        store: &Shared<StoreLog>,
        parked: &[u128],
        pages: &Shared<PageLog>,
    ) -> (App, Shared<Log>, Vec<String>) {
        let log: Shared<Log> = Rc::default();
        let (app, problems) = StripApp::start(
            FakeTerminals(Rc::clone(&log)),
            FakePages(Rc::clone(pages)),
            FakeClipboard(Rc::default()),
            desktop(),
            settings(),
            here(),
            Past {
                store: Box::new(FakeStripStore(Rc::clone(store))),
                sessions: Some(listed(parked)),
            },
        )
        .unwrap_or_else(|_| panic!("the fake opens every terminal"));
        (app, log, problems)
    }

    /// Everything `store` was asked to keep, which it then recalls.
    fn close_window(store: &Shared<StoreLog>) -> SavedStrip {
        let mut store = store.borrow_mut();
        let last = store.kept.pop().expect("nothing was kept");
        store.recalled = Recalled {
            strips: vec![last.clone()],
            ..Recalled::default()
        };
        store.kept.clear();
        last
    }

    #[test]
    fn a_window_comes_back_as_it_was_left() {
        let store: Shared<StoreLog> = Rc::default();
        let pages = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[1, 2], &pages);
        open_page(&mut app);
        *page_states(&pages)[0].url.borrow_mut() = Some(home());
        press(&mut app, ALT_SHIFT, "h");
        press(&mut app, ALT, "f");
        press(&mut app, ALT, "1");
        app.keep_columns().unwrap();
        let left = close_window(&store);
        let (mut again, log, problems) = app_that_recalls(&store, &[1, 2], &pages);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(starts(&log), [Start::Attach(1), Start::Attach(2)]);
        assert_eq!(pages.borrow().opened[1].1, home());
        assert_eq!(again.strip().focused_index(), 1);
        assert_eq!(again.strip().columns()[2].width, Width::TwoThirds);
        *page_states(&pages)[1].url.borrow_mut() = Some(home());
        again.keep_columns().unwrap();
        assert_eq!(store.borrow().kept, [left]);
    }

    #[test]
    fn columns_are_kept_when_they_change_and_not_otherwise() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[1, 2], &Rc::default());
        app.keep_columns().unwrap();
        press(&mut app, Modifiers::default(), "a");
        app.keep_columns().unwrap();
        assert_eq!(store.borrow().kept.len(), 1);
        press(&mut app, ALT, "h");
        app.keep_columns().unwrap();
        assert_eq!(store.borrow().kept.len(), 2);
        assert_eq!(store.borrow().kept[1].focused, 1);
    }

    #[test]
    fn a_column_the_daemon_has_not_answered_for_is_kept_once_it_has() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, log, _) = app_that_recalls(&store, &[], &Rc::default());
        app.keep_columns().unwrap();
        assert_eq!(store.borrow().kept[0].columns.len(), 1);
        assert_eq!(store.borrow().kept[0].focused, 0);
        log.borrow().sessions[0].set(Some(9));
        app.keep_columns().unwrap();
        let shell = SavedPane::Terminal(SavedTerminal {
            directory: Some(PathBuf::from("/home/me")),
            ..SavedTerminal::of(9)
        });
        assert_eq!(store.borrow().kept[1].columns[1].item, shell);
        assert_eq!(store.borrow().kept[1].focused, 1);
    }

    #[test]
    fn the_terminal_over_the_columns_comes_back_out_of_sight() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, log, _) = app_that_recalls(&store, &[4], &Rc::default());
        press(&mut app, ALT, "t");
        log.borrow().sessions[1].set(Some(7));
        app.keep_columns().unwrap();
        let left = close_window(&store);
        let (mut again, log, _) = app_that_recalls(&store, &[4, 7], &Rc::default());
        assert_eq!(starts(&log), [Start::Attach(4), Start::Attach(7)]);
        assert_eq!(again.strip().len(), 2);
        assert!(again.drop_down().is_none());
        again.keep_columns().unwrap();
        assert_eq!(store.borrow().kept, [left]);
        press(&mut again, ALT, "t");
        assert_eq!(again.drop_down().and_then(Pane::session), Some(7));
    }

    #[test]
    fn a_closed_terminal_is_kept_as_about_to_end_until_it_has() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[1, 2], &Rc::default());
        app.settings.bring_back_within = MINUTE;
        press(&mut app, CMD, "w");
        app.keep_columns().unwrap();
        assert_eq!(store.borrow().kept[0].closing, [2]);
        let start = Instant::now();
        app.end_closed(start);
        app.end_closed(start + MINUTE);
        app.keep_columns().unwrap();
        assert_eq!(store.borrow().kept[1].closing, []);
    }

    #[test]
    fn a_command_that_ended_is_not_kept_and_one_still_running_is() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, log, _) = app_that_recalls(&store, &[4], &Rc::default());
        ask(&mut app, 4, Wanted::Terminal(run_make()));
        log.borrow().sessions[1].set(Some(5));
        app.keep_columns().unwrap();
        let Start::Run { command, .. } = run_make() else {
            panic!("it runs a command");
        };
        let running = SavedPane::Terminal(SavedTerminal {
            session: 5,
            command: Some(command),
            directory: Some(PathBuf::from("/srv")),
        });
        assert_eq!(store.borrow().kept[0].columns[2].item, running);
        let (pane, _) = log.borrow().opened[1];
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        app.keep_columns().unwrap();
        assert_eq!(store.borrow().kept[1].columns.len(), 2);
    }

    #[test]
    fn after_the_daemon_restarted_shells_start_where_they_were_and_a_command_is_offered() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, log, _) = app_that_recalls(&store, &[4], &Rc::default());
        report_cwd(&mut app, &log, "file:///srv/work");
        ask(&mut app, 4, Wanted::Terminal(run_make()));
        log.borrow().sessions[1].set(Some(5));
        app.keep_columns().unwrap();
        close_window(&store);
        let (mut app, log, _) = app_that_recalls(&store, &[], &Rc::default());
        assert_eq!(starts(&log), [create_in("/srv/work"), Start::Attach(5)]);
        assert_eq!(app.strip().focused_index(), 1);
        let (command, _) = log.borrow().opened[1];
        end_session(&mut app, command, lost(false));
        app.keep_columns().unwrap();
        let kept = store.borrow().kept[0].columns.last().unwrap().item.clone();
        assert!(matches!(kept, SavedPane::Terminal(terminal) if terminal.command.is_some()));
        press(&mut app, ALT, "l");
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[2], (command, run_make()));
    }

    #[test]
    fn a_store_that_fails_is_told_of_once_until_it_works_again() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[1, 2], &Rc::default());
        let mut keep_after = |key: &str, refusal: Option<&str>| {
            store.borrow_mut().refusal = refusal.map(str::to_owned);
            press(&mut app, ALT, key);
            app.keep_columns()
        };
        assert_eq!(keep_after("1", Some("full")), Err("full".to_owned()));
        assert_eq!(keep_after("2", Some("full")), Ok(()));
        assert_eq!(keep_after("1", None), Ok(()));
        assert_eq!(keep_after("2", Some("full")), Err("full".to_owned()));
    }

    #[test]
    fn a_page_that_cannot_come_back_is_told_of_and_does_not_keep_the_window_from_starting() {
        let store: Shared<StoreLog> = Rc::default();
        let half = |item| Column {
            item,
            width: Width::Half,
        };
        store.borrow_mut().recalled = Recalled {
            strips: vec![SavedStrip {
                columns: vec![
                    half(SavedPane::Dashboard),
                    half(SavedPane::Page(home())),
                    half(SavedPane::attached_to(1)),
                ],
                focused: 2,
                ..SavedStrip::default()
            }],
            problems: vec!["torn".to_owned()],
            ..Recalled::default()
        };
        let pages: Shared<PageLog> = Rc::default();
        pages.borrow_mut().refuse_next_open = true;
        let (app, _, problems) = app_that_recalls(&store, &[1], &pages);
        assert_eq!(shown_sessions(&app), [Some(1)]);
        assert_eq!(app.strip().focused_index(), 1);
        assert_eq!(problems.len(), 2);
        assert_eq!(problems[0], "torn");
        assert!(problems[1].starts_with("https://example.test/ could not be opened again"));
    }

    /// The panes in their columns, from left to right, without the dashboard.
    fn pane_ids(app: &App) -> Vec<PaneId> {
        app.strip().items().filter_map(Pane::id).collect()
    }

    #[test]
    fn a_page_the_focused_page_asks_for_opens_right_of_it_and_takes_the_focus() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_page(&mut app);
        press(&mut app, ALT, "h");
        let before = pane_ids(&app);
        let (opener, _) = pages.borrow().opened[0].clone();
        assert_eq!(
            app.handle(AppEvent::PageRequested { opener }),
            Flow::Continue
        );
        let [(new, asked)] = pages.borrow().opened_for[..] else {
            panic!("expected one page to open");
        };
        assert_eq!(asked, opener);
        assert_eq!(pane_ids(&app), vec![before[0], before[1], new, before[2]]);
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(new));
    }

    #[test]
    fn a_page_asked_for_out_of_focus_opens_right_of_the_one_that_asked_and_leaves_the_focus() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        press(&mut app, ALT, "c");
        let before = pane_ids(&app);
        let (opener, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageRequested { opener });
        let (new, _) = pages.borrow().opened_for[0];
        assert_eq!(pane_ids(&app), vec![before[0], opener, new, before[2]]);
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(before[2]));
    }

    #[test]
    fn a_page_that_opens_for_the_focused_page_clears_its_hints() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_hints(&mut app, &pages);
        let (opener, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageRequested { opener });
        press(&mut app, ALT, "h");
        assert!(!focused_hints_open(&app));
    }

    #[test]
    fn a_page_opened_for_another_can_ask_for_one_itself() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let (opener, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageRequested { opener });
        let (second, _) = pages.borrow().opened_for[0];
        app.handle(AppEvent::PageRequested { opener: second });
        let (third, asked) = pages.borrow().opened_for[1];
        assert_eq!(asked, second);
        assert_eq!(pane_ids(&app)[1..], [opener, second, third]);
    }

    #[test]
    fn a_page_asked_for_that_cannot_open_leaves_the_strip_as_it_was() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        pages.borrow_mut().refuse_next_open = true;
        let before = pane_ids(&app);
        let (opener, _) = pages.borrow().opened[0].clone();
        assert_eq!(
            app.handle(AppEvent::PageRequested { opener }),
            Flow::Continue
        );
        assert_eq!(pane_ids(&app), before);
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(opener));
    }

    #[test]
    fn a_page_asked_for_by_a_column_already_closed_does_not_open() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let (opener, _) = pages.borrow().opened[0].clone();
        press(&mut app, CMD, "w");
        app.handle(AppEvent::PageRequested { opener });
        assert_eq!(pages.borrow().opened_for, vec![]);
        assert_eq!(app.strip().len(), 2);
    }

    /// Opens a page and another that it asks for, naming both.
    fn open_page_with_a_requested_one(app: &mut App, pages: &RefCell<PageLog>) -> (PaneId, PaneId) {
        open_page(app);
        let (opener, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageRequested { opener });
        let (requested, _) = pages.borrow().opened_for[0];
        (opener, requested)
    }

    #[test]
    fn a_page_another_asked_for_takes_its_column_along_when_it_closes_itself() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        let (opener, requested) = open_page_with_a_requested_one(&mut app, &pages);
        let flow = app.handle(AppEvent::PageClosed { pane: requested });
        assert_eq!(flow, Flow::Continue);
        assert_eq!(pages.borrow().closed, vec![requested]);
        assert_eq!(pane_ids(&app)[1..], [opener]);
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(opener));
    }

    #[test]
    fn a_page_closing_itself_out_of_focus_leaves_the_focus_where_it_is() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        let (_, requested) = open_page_with_a_requested_one(&mut app, &pages);
        press(&mut app, ALT, "c");
        let focused = app.strip().focused().and_then(Pane::id);
        app.handle(AppEvent::PageClosed { pane: requested });
        assert_eq!(pages.borrow().closed, vec![requested]);
        assert_eq!(app.strip().focused().and_then(Pane::id), focused);
    }

    #[test]
    fn a_page_the_user_opened_takes_its_column_along_too() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let (pane, _) = pages.borrow().opened[0].clone();
        assert_eq!(app.handle(AppEvent::PageClosed { pane }), Flow::Continue);
        assert_eq!(pages.borrow().closed, vec![pane]);
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn a_page_that_closed_itself_after_its_column_did_changes_nothing() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        let (_, requested) = open_page_with_a_requested_one(&mut app, &pages);
        press(&mut app, CMD, "w");
        app.handle(AppEvent::PageClosed { pane: requested });
        assert_eq!(pages.borrow().closed, vec![requested]);
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn focusing_a_pane_by_its_id_focuses_its_column() {
        let (mut app, log, pages) = app_with_pages(&[1, 2]);
        open_page(&mut app);
        let (page, _) = pages.borrow().opened[0].clone();
        let (first_terminal, _) = log.borrow().opened[0];
        app.focus_pane(first_terminal);
        assert_eq!(app.strip().focused_index(), 1);
        app.focus_pane(page);
        assert_eq!(app.strip().focused_index(), 3);
        let unknown = {
            let mut ids = PaneIds::default();
            let mut id = ids.allocate();
            for _ in 0..3 {
                id = ids.allocate();
            }
            id
        };
        app.focus_pane(unknown);
        assert_eq!(app.strip().focused_index(), 3);
    }

    #[test]
    fn a_page_is_titled_by_its_own_title() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        assert_eq!(app.title(), APP_TITLE);
        *page_states(&pages)[0].title.borrow_mut() = Some("Servo".to_owned());
        assert_eq!(app.title(), "Servo");
    }

    #[test]
    fn the_dashboard_lists_terminals_and_leaves_pages_out() {
        let (mut app, log, _pages) = app_with_pages(&[1]);
        open_page(&mut app);
        app.list_columns_on_the_dashboard();
        let (terminal, _) = log.borrow().opened[0];
        let keys: Vec<PaneId> = app.panes_mut().1.rows().iter().map(|row| row.key).collect();
        assert_eq!(keys, vec![terminal]);
    }

    #[test]
    fn a_key_on_a_focused_page_reaches_the_page_with_its_release() {
        let (mut app, log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let pressed = stroke(typed("x"));
        let released = release(&pressed);
        app.key(Some(chord(Modifiers::default(), "x")), &pressed)
            .unwrap();
        app.key_released(&released);
        assert_eq!(
            pages.borrow().calls,
            vec![Call::Key(pressed), Call::Key(released)]
        );
        assert!(log.borrow().keys.is_empty());
    }

    #[test]
    fn a_release_on_a_focused_terminal_goes_nowhere() {
        let (mut app, log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        press(&mut app, ALT, "h");
        app.key_released(&release(&stroke(typed("x"))));
        assert!(pages.borrow().calls.is_empty());
        assert!(log.borrow().keys.is_empty());
    }

    /// The press of `input` on the physical key `code`, apart from the key every other stroke here is pressed on.
    fn stroke_on(code: u32, input: KeyInput) -> KeyStroke {
        KeyStroke {
            code: KeyCode(code),
            ..stroke(input)
        }
    }

    #[test]
    fn the_release_of_a_strip_chord_reaches_no_page() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        let alt_b = stroke(KeyInput {
            modifiers: ALT,
            ..typed("b")
        });
        app.key(Some(chord(ALT, "b")), &alt_b).unwrap();
        app.key_released(&release(&alt_b));
        assert_eq!(pages.borrow().keys, vec![]);
    }

    #[test]
    fn a_key_released_after_the_focus_moved_on_goes_up_on_the_page_it_went_down_on() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_page(&mut app);
        press(&mut app, ALT, "h");
        let (first, _) = pages.borrow().opened[0].clone();
        let x = stroke_on(2, typed("x"));
        app.key(Some(chord(Modifiers::default(), "x")), &x).unwrap();
        press(&mut app, ALT, "l");
        app.key_released(&release(&x));
        assert_eq!(
            pages.borrow().keys,
            vec![(first, x.clone()), (first, release(&x))]
        );
    }

    #[test]
    fn a_key_whose_page_closed_before_it_went_up_reaches_no_other_page() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_page(&mut app);
        let x = stroke_on(2, typed("x"));
        app.key(Some(chord(Modifiers::default(), "x")), &x).unwrap();
        press(&mut app, CMD, "w");
        app.key_released(&release(&x));
        assert_eq!(pages.borrow().keys.len(), 1);
    }

    #[test]
    fn handing_back_the_terminals_drops_the_pages_before_their_engine() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_page(&mut app);
        drop(app.into_terminals());
        assert_eq!(pages.borrow().dropped, vec!["page", "page", "pages"]);
    }

    fn focused_hints_open(app: &App) -> bool {
        matches!(
            app.strip().focused(),
            Some(Pane::Page { control, .. }) if matches!(control.overlay(), Overlay::Hints { .. })
        )
    }

    /// The request for clickables the pages were sent last.
    fn latest_request(pages: &RefCell<PageLog>) -> ClickablesRequest {
        *pages
            .borrow()
            .clickables_requests
            .last()
            .expect("no request for clickables")
    }

    /// Presses `f` on the focused page and answers it with one clickable, so that hints are open.
    fn open_hints(app: &mut App, pages: &RefCell<PageLog>) {
        let (pane, _) = pages.borrow().opened[0].clone();
        press(app, Modifiers::default(), "f");
        app.handle(AppEvent::Clickables {
            pane,
            request: latest_request(pages),
            targets: vec![rect(0.0, 0.0)],
        });
        assert!(focused_hints_open(app));
    }

    #[test]
    fn the_page_keys_claim_a_bound_key_and_its_release_before_the_page_sees_them() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let j = stroke(typed("j"));
        app.key(Some(chord(Modifiers::default(), "j")), &j).unwrap();
        app.key_released(&release(&j));
        assert_eq!(pages.borrow().calls, vec![Call::Scroll(Scroll::StepDown)]);
    }

    #[test]
    fn clickables_label_the_page_that_asked_and_typing_a_label_clicks_it() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_hints(&mut app, &pages);
        press(&mut app, Modifiers::default(), "a");
        assert_eq!(
            pages.borrow().calls,
            vec![Call::FindClickables, Call::Click(Point { x: 5.0, y: 10.0 })]
        );
        assert!(!focused_hints_open(&app));
    }

    #[test]
    fn gx_shows_the_focused_page_in_the_default_browser() {
        let pages = Rc::new(RefCell::new(PageLog::default()));
        let shown = Rc::default();
        let (mut app, _) = StripApp::start(
            FakeTerminals(Rc::default()),
            FakePages(Rc::clone(&pages)),
            FakeClipboard(Rc::default()),
            Desktop {
                browser: Box::new(FakeDefaultBrowser(Rc::clone(&shown))),
                ..desktop()
            },
            settings(),
            here(),
            left_behind(&[]),
        )
        .unwrap_or_else(|_| panic!("the fake opens every terminal"));
        open_page(&mut app);
        *page_states(&pages)[0].url.borrow_mut() = Some(home());
        press(&mut app, Modifiers::default(), "g");
        press(&mut app, Modifiers::default(), "x");
        assert_eq!(*shown.borrow(), vec![home()]);
    }

    #[test]
    fn focus_moving_away_clears_the_hints() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_hints(&mut app, &pages);
        press(&mut app, ALT, "h");
        press(&mut app, ALT, "l");
        assert!(!focused_hints_open(&app));
    }

    #[test]
    fn opening_a_page_clears_the_hints_of_the_page_that_had_focus() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_hints(&mut app, &pages);
        app.open_page(home()).unwrap();
        press(&mut app, ALT, "h");
        assert!(!focused_hints_open(&app));
    }

    #[test]
    fn clickables_arriving_after_focus_moved_away_open_nothing() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let (pane, _) = pages.borrow().opened[0].clone();
        press(&mut app, Modifiers::default(), "f");
        press(&mut app, ALT, "h");
        app.handle(AppEvent::Clickables {
            pane,
            request: latest_request(&pages),
            targets: vec![rect(0.0, 0.0)],
        });
        press(&mut app, ALT, "l");
        assert!(!focused_hints_open(&app));
    }

    #[test]
    fn clickables_for_a_column_already_closed_change_nothing() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let (pane, _) = pages.borrow().opened[0].clone();
        press(&mut app, Modifiers::default(), "f");
        press(&mut app, CMD, "w");
        let flow = app.handle(AppEvent::Clickables {
            pane,
            request: latest_request(&pages),
            targets: vec![rect(0.0, 0.0)],
        });
        assert_eq!(flow, Flow::Continue);
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn the_prompt_of_the_focused_page_is_edited_and_submitted_through_the_strip() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        assert_eq!(app.prompt_mut(), None);
        open_page(&mut app);
        press(&mut app, Modifiers::default(), "/");
        app.prompt_mut().unwrap().push_str("foo");
        app.submit_prompt();
        assert_eq!(pages.borrow().calls, vec![Call::Find("foo".to_owned())]);
        assert_eq!(app.prompt_mut(), None);
    }

    #[test]
    fn text_to_look_for_in_the_focused_terminal_is_edited_and_submitted_through_the_strip() {
        let (mut app, _log) = app_with(&[]);
        press(&mut app, ALT, "q");
        press(&mut app, Modifiers::default(), "/");
        app.prompt_mut().unwrap().push_str("foo");
        app.submit_prompt();
        assert_eq!(app.prompt_mut(), None);
        let Some(Pane::Terminal { control, .. }) = app.strip().focused() else {
            panic!("no terminal is focused");
        };
        assert!(control.copy_mode().unwrap().misses());
    }

    #[test]
    fn moving_the_focus_off_a_terminal_closes_the_prompt_over_it() {
        let (mut app, _log) = app_with(&[]);
        press(&mut app, ALT, "q");
        press(&mut app, Modifiers::default(), "/");
        press(&mut app, ALT, "h");
        press(&mut app, ALT, "l");
        assert_eq!(app.prompt_mut(), None);
    }

    #[test]
    fn dismissing_the_prompt_through_the_strip_closes_it_without_acting() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        press(&mut app, Modifiers::default(), "o");
        app.dismiss_prompt();
        app.submit_prompt();
        assert_eq!(app.prompt_mut(), None);
        assert_eq!(pages.borrow().calls, vec![]);
    }

    /// An app holding the terminals of sessions 4 and 5, the latter focused.
    fn app_with_two_terminals() -> (App, Shared<Log>, Shared<PageLog>) {
        let (app, log, pages) = app_with_pages(&[4, 5]);
        for (opened, session) in log.borrow().sessions.iter().zip([4, 5]) {
            opened.set(Some(session));
        }
        (app, log, pages)
    }

    /// Has a program in the terminal of session `asker` ask for `wanted`.
    fn ask(app: &mut App, asker: u128, wanted: Wanted) -> Option<Answer> {
        let (answer, answered) = std::sync::mpsc::channel();
        app.handle(AppEvent::ColumnRequested(ColumnRequest {
            asker,
            wanted,
            reply: Reply::new(move |said| answer.send(said).unwrap()),
        }));
        answered.try_recv().ok()
    }

    /// What is told over the page at `index`, or `None` when no page is there or nothing is told.
    fn asked_by(app: &App, index: usize) -> Option<String> {
        match app.strip().items().nth(index) {
            Some(Pane::Page { asked_by, .. }) => asked_by.clone(),
            _ => None,
        }
    }

    #[test]
    fn a_program_puts_text_on_the_clipboard_only_where_the_user_lets_it() {
        let (mut app, _log, _pages, clipboard) = app_with_clipboard(&[]);
        let copy = |app: &mut App, text: &str| {
            app.handle(AppEvent::ProgramCopied {
                text: text.to_owned(),
            })
        };
        copy(&mut app, "unasked");
        app.settings.programs_copy = true;
        copy(&mut app, "");
        copy(&mut app, "asked");
        assert_eq!(clipboard.borrow().copied, vec!["asked".to_owned()]);
    }

    #[test]
    fn a_page_a_program_asks_for_opens_right_of_its_terminal_without_the_focus() {
        for (asker, page) in [(4, 2), (5, 3)] {
            let (mut app, _log, pages) = app_with_two_terminals();
            assert_eq!(
                ask(&mut app, asker, Wanted::Page(home())),
                Some(Answer::Opened)
            );
            assert_eq!(pages.borrow().opened[0].1, home());
            assert!(asked_by(&app, page).is_some(), "{asker}");
            assert!(matches!(
                app.strip().focused(),
                Some(Pane::Terminal { view, .. }) if view.session() == Some(5)
            ));
        }
    }

    fn run_make() -> Start {
        Start::Run {
            cwd: PathBuf::from("/srv"),
            command: Command {
                program: "make".to_owned(),
                args: vec![],
            },
        }
    }

    #[test]
    fn a_command_that_ends_keeps_its_column_and_leaves_no_session_behind() {
        let (mut app, log, _pages) = app_with_two_terminals();
        ask(&mut app, 5, Wanted::Terminal(run_make()));
        log.borrow().sessions[2].set(Some(6));
        let (pane, _) = log.borrow().opened[2].clone();
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 4);
        assert_eq!(log.borrow().destroyed, vec![6]);
        press(&mut app, ALT, "l");
        press(&mut app, CMD, "w");
        assert_eq!(app.strip().len(), 3);
        assert_eq!(log.borrow().destroyed.len(), 1);
    }

    #[test]
    fn a_shell_started_where_a_command_ended_closes_its_column_when_it_exits() {
        let (mut app, log, _pages) = app_with_two_terminals();
        ask(&mut app, 5, Wanted::Terminal(run_make()));
        let (pane, _) = log.borrow().opened[2].clone();
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        press(&mut app, ALT, "l");
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[3], (pane, create_in("/srv")));
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn a_terminal_a_program_asks_for_opens_right_of_its_own_without_the_focus() {
        let (mut app, log, _pages) = app_with_two_terminals();
        let run = run_make();
        let answer = ask(&mut app, 4, Wanted::Terminal(run.clone()));
        assert_eq!(answer, Some(Answer::Opened));
        assert_eq!(last_start(&log), Some(run));
        let opened = log.borrow().opened[2].0;
        assert_eq!(app.strip().items().nth(2).unwrap().id(), Some(opened));
        assert_eq!(app.strip().focused_index(), 3);
    }

    #[test]
    fn a_requested_page_names_the_terminal_that_asked_until_a_key_is_pressed_on_it() {
        let (mut app, _log, _pages) = app_with_two_terminals();
        app.handle(AppEvent::Cwd(CwdChange {
            session: 5,
            cwd: Some("file:///home/me/a%E2%80%AEb".to_owned()),
        }));
        ask(&mut app, 5, Wanted::Page(home()));
        let told = Some("opened by the terminal in ~/ab".to_owned());
        assert_eq!(asked_by(&app, 3), told);
        press(&mut app, ALT, "l");
        assert_eq!(asked_by(&app, 3), told);
        press(&mut app, Modifiers::default(), "j");
        assert_eq!(asked_by(&app, 3), None);
    }

    #[test]
    fn a_terminal_that_reported_no_directory_asks_as_a_terminal() {
        let (mut app, _log, _pages) = app_with_two_terminals();
        ask(&mut app, 5, Wanted::Page(home()));
        assert_eq!(asked_by(&app, 3).as_deref(), Some("opened by a terminal"));
    }

    #[test]
    fn a_program_in_no_terminal_of_the_window_opens_nothing() {
        let (mut app, _log, _pages) = app_with_two_terminals();
        let answer = ask(&mut app, 6, Wanted::Page(home()));
        assert_eq!(answer, Some(Answer::NotHere));
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn a_column_that_cannot_be_opened_for_a_program_is_answered_as_failed() {
        let (mut app, log, pages) = app_with_two_terminals();
        pages.borrow_mut().refuse_next_open = true;
        log.borrow_mut().refuse_next_open = true;
        for wanted in [
            Wanted::Page(home()),
            Wanted::Terminal(Start::Create { cwd: None }),
        ] {
            assert_eq!(ask(&mut app, 5, wanted), Some(Answer::Failed));
        }
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn programs_open_no_more_columns_than_they_may_until_one_closes() {
        let (mut app, _log, pages) = app_with_two_terminals();
        for _ in 0..MOST_REQUESTED {
            let answer = ask(&mut app, 4, Wanted::Page(home()));
            assert_eq!(answer, Some(Answer::Opened));
        }
        for asker in [4, 5] {
            let answer = ask(&mut app, asker, Wanted::Page(home()));
            assert_eq!(answer, Some(Answer::TooMany));
        }
        let (pane, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageClosed { pane });
        let answer = ask(&mut app, 5, Wanted::Page(home()));
        assert_eq!(answer, Some(Answer::Opened));
    }

    /// Starts copy mode on the focused terminal, which shows `hello world` with its cursor at the start.
    fn enter_copy_mode(app: &mut App, log: &RefCell<Log>) {
        log.borrow_mut().screen = screen(12, &[hard("hello world")]);
        press(app, ALT, "q");
        assert_eq!(in_copy_mode(app), 1);
    }

    /// How many terminals are in copy mode.
    fn in_copy_mode(app: &App) -> usize {
        let on = |pane: &&Pane<_, _>| matches!(pane, Pane::Terminal { control, .. } if control.copy_mode().is_some());
        app.strip().items().filter(on).count()
    }

    #[test]
    fn keys_in_copy_mode_stay_out_of_the_terminal_and_y_copies_what_they_selected() {
        let (mut app, log, _pages, clipboard) = app_with_clipboard(&[]);
        enter_copy_mode(&mut app, &log);
        for key in ["w", "v", "e", "x", "y"] {
            press(&mut app, Modifiers::default(), key);
        }
        assert_eq!(clipboard.borrow().copied, vec!["world".to_owned()]);
        assert!(log.borrow().keys.is_empty());
        assert_eq!(in_copy_mode(&app), 0);
        press(&mut app, Modifiers::default(), "a");
        assert_eq!(log.borrow().keys, vec![typed("a")]);
    }

    #[test]
    fn a_history_goes_to_the_copy_mode_of_the_terminal_that_read_it() {
        let (mut app, log, _pages, clipboard) = app_with_clipboard(&[]);
        press(&mut app, ALT, "c");
        let panes: Vec<PaneId> = log.borrow().opened.iter().map(|(pane, _)| *pane).collect();
        enter_copy_mode(&mut app, &log);
        let history = || History {
            text: screen(12, &[hard("old"), hard("hello world")]),
            below: 0,
        };
        for pane in panes {
            log.borrow_mut().history = Some(history());
            app.handle(AppEvent::HistoryRead { pane });
        }
        for key in ["k", "v", "e", "y"] {
            press(&mut app, Modifiers::default(), key);
        }
        assert_eq!(clipboard.borrow().copied, vec!["old".to_owned()]);
    }

    #[test]
    fn a_link_picked_in_a_terminal_opens_a_page_beside_it() {
        let (mut app, log, pages) = app_with_pages(&[]);
        log.borrow_mut().screen = screen(20, &[hard("https://a.example/")]);
        press(&mut app, ALT, "o");
        press(&mut app, Modifiers::default(), "a");
        let opened: Vec<String> = pages
            .borrow()
            .opened
            .iter()
            .map(|(_, url)| url.to_string())
            .collect();
        assert_eq!(opened, ["https://a.example/"]);
        assert_eq!(app.strip().focused_index(), 2);
    }

    #[test]
    fn entering_copy_mode_takes_what_a_terminal_finished_off_the_dashboard() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        enter_copy_mode(&mut app, &log);
        assert_eq!(shown_state(&mut app), None);
    }

    #[test]
    fn scrolling_a_terminal_takes_what_it_finished_off_the_dashboard() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        press(&mut app, ALT, "u");
        assert_eq!(log.borrow().scrolled, vec![Scroll::HalfPageUp]);
        assert_eq!(shown_state(&mut app), None);
    }

    #[test]
    fn cmd_v_pastes_into_the_focused_terminal_and_counts_as_having_read_it() {
        let (mut app, log, _pages, clipboard) = app_with_clipboard(&[]);
        report_status(&mut app, &log, "done");
        clipboard.borrow_mut().holds = Some("text".to_owned());
        press(&mut app, CMD, "v");
        assert_eq!(log.borrow().pasted, vec!["text".to_owned()]);
        assert_eq!(shown_state(&mut app), None);
    }

    #[test]
    fn cmd_v_off_a_terminal_leaves_the_clipboard_alone() {
        let (mut app, log, _pages, clipboard) = app_with_clipboard(&[]);
        clipboard.borrow_mut().refuse_next = true;
        focus_dashboard(&mut app);
        press(&mut app, CMD, "v");
        assert!(log.borrow().pasted.is_empty());
        assert!(clipboard.borrow().refuse_next);
    }

    fn font_sizes(log: &RefCell<Log>) -> Vec<f32> {
        let log = log.borrow();
        log.font_sizes.iter().map(|size| size.get()).collect()
    }

    #[test]
    fn the_font_size_changes_for_every_terminal_and_for_those_opened_later() {
        let (mut app, log) = app_with(&[1, 2]);
        assert_eq!(font_sizes(&log), vec![14.0, 14.0]);
        press(&mut app, CMD, "=");
        assert_eq!(font_sizes(&log), vec![15.0, 15.0]);
        press(&mut app, ALT, "c");
        log.borrow().sessions[0].set(Some(1));
        let _ = ask(&mut app, 1, Wanted::Terminal(run_make()));
        assert_eq!(font_sizes(&log), vec![15.0; 4]);
        press(&mut app, CMD, "0");
        assert_eq!(font_sizes(&log), vec![14.0; 4]);
    }

    #[test]
    fn changing_the_font_size_ends_copy_mode_and_resetting_an_unchanged_one_does_not() {
        let (mut app, log) = app_with(&[]);
        enter_copy_mode(&mut app, &log);
        press(&mut app, CMD, "0");
        assert_eq!(in_copy_mode(&app), 1);
        press(&mut app, CMD, "-");
        assert_eq!(in_copy_mode(&app), 0);
    }

    #[test]
    fn a_strip_chord_moving_focus_off_a_terminal_ends_its_copy_mode() {
        let (mut app, log) = app_with(&[]);
        enter_copy_mode(&mut app, &log);
        press(&mut app, ALT, "h");
        assert_eq!(app.strip().focused_index(), 0);
        assert_eq!(in_copy_mode(&app), 0);
        press(&mut app, ALT, "l");
        press(&mut app, Modifiers::default(), "a");
        assert_eq!(log.borrow().keys, vec![typed("a")]);
    }

    #[test]
    fn focusing_another_pane_by_its_id_ends_the_copy_mode_of_a_terminal() {
        let (mut app, log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        press(&mut app, ALT, "h");
        enter_copy_mode(&mut app, &log);
        let (page, _) = pages.borrow().opened[0].clone();
        app.focus_pane(page);
        assert_eq!(in_copy_mode(&app), 0);
    }

    #[test]
    fn closing_a_terminal_in_copy_mode_destroys_its_session_as_usual() {
        let (mut app, log) = app_with(&[]);
        log.borrow().sessions[0].set(Some(3));
        enter_copy_mode(&mut app, &log);
        assert_eq!(press(&mut app, CMD, "w"), Flow::Continue);
        assert_eq!(log.borrow().destroyed, vec![3]);
        assert_eq!(app.strip().len(), 1);
    }

    #[test]
    fn a_selection_the_clipboard_refused_is_reported_with_copy_mode_still_on() {
        let (mut app, log, _pages, clipboard) = app_with_clipboard(&[]);
        enter_copy_mode(&mut app, &log);
        press(&mut app, Modifiers::default(), "v");
        clipboard.borrow_mut().refuse_next = true;
        let y = stroke(typed("y"));
        assert_eq!(
            app.key(Some(chord(Modifiers::default(), "y")), &y).err(),
            Some(KeyFailed::Clipboard(Unreachable))
        );
        assert_eq!(in_copy_mode(&app), 1);
    }

    /// An app with the terminal over the columns in sight, and the log of its terminals, that one last.
    fn app_with_drop_down() -> (App, Shared<Log>) {
        let (mut app, log) = app_with(&[4]);
        log.borrow().sessions[0].set(Some(4));
        press(&mut app, ALT, "t");
        log.borrow().sessions[1].set(Some(7));
        (app, log)
    }

    #[test]
    fn a_terminal_comes_up_over_the_columns_and_is_put_away_with_its_session_running() {
        let (mut app, log) = app_with_drop_down();
        assert_eq!(app.drop_down().and_then(Pane::session), Some(7));
        assert_eq!(app.strip().len(), 2);
        press(&mut app, ALT, "t");
        assert!(app.drop_down().is_none());
        press(&mut app, ALT, "t");
        assert_eq!(app.drop_down().and_then(Pane::session), Some(7));
        assert_eq!(log.borrow().opened.len(), 2);
        assert!(log.borrow().destroyed.is_empty());
    }

    #[test]
    fn the_terminal_over_the_columns_starts_where_the_focused_one_is() {
        let (mut app, log) = app_with(&[4]);
        log.borrow().sessions[0].set(Some(4));
        report_cwd(&mut app, &log, "file:///srv/a");
        press(&mut app, ALT, "t");
        assert_eq!(last_start(&log), Some(create_in("/srv/a")));
    }

    #[test]
    fn a_terminal_that_cannot_be_opened_over_the_columns_is_an_error() {
        let (mut app, log) = app_with(&[4]);
        log.borrow_mut().refuse_next_open = true;
        let outcome = app.key(Some(chord(ALT, "t")), &stroke(typed("t")));
        assert_eq!(outcome, Err(KeyFailed::Terminal(Refused)));
        assert!(app.drop_down().is_none());
    }

    #[test]
    fn closing_the_terminal_over_the_columns_ends_its_session_and_leaves_the_columns() {
        let (mut app, log) = app_with_drop_down();
        press(&mut app, CMD, "w");
        assert_eq!(log.borrow().destroyed, vec![7]);
        assert_eq!(app.strip().len(), 2);
        press(&mut app, ALT, "t");
        assert_eq!(log.borrow().opened.len(), 3);
    }

    #[test]
    fn the_terminal_over_the_columns_goes_when_its_shell_exits() {
        let (mut app, log) = app_with_drop_down();
        let (pane, _) = log.borrow().opened[1].clone();
        assert_eq!(
            end_session(&mut app, pane, SessionEnd::Exited { failed: false }),
            Flow::Continue
        );
        assert!(app.drop_down().is_none());
        assert_eq!(app.strip().len(), 2);
        assert_eq!(log.borrow().destroyed, vec![7]);
    }

    #[test]
    fn the_terminal_over_the_columns_that_lost_its_session_gets_another_with_enter() {
        let (mut app, log) = app_with_drop_down();
        let (pane, _) = log.borrow().opened[1].clone();
        let lost = Lost {
            reason: "gone".to_owned(),
            may_go_on: true,
        };
        end_session(&mut app, pane, SessionEnd::Lost(lost));
        let enter = KeyInput {
            key: Key::Enter,
            ..typed("\r")
        };
        app.key(None, &stroke(enter)).unwrap();
        assert_eq!(log.borrow().opened[2], (pane, Start::Attach(7)));
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn asking_for_something_among_the_columns_puts_the_terminal_over_them_away() {
        for key in ["h", "f", "c", "b"] {
            let (mut app, _log) = app_with_drop_down();
            press(&mut app, ALT, key);
            assert!(app.drop_down().is_none(), "{key}");
        }
        let (mut app, _log) = app_with_drop_down();
        app.open_page(home()).unwrap();
        assert!(app.drop_down().is_none());
    }

    #[test]
    fn the_terminal_over_the_columns_takes_the_font_size_and_stays() {
        let (mut app, log) = app_with_drop_down();
        press(&mut app, CMD, "=");
        assert_eq!(font_sizes(&log), vec![15.0, 15.0]);
        assert!(app.drop_down().is_some());
    }

    #[test]
    fn a_prompt_over_a_column_closes_when_the_terminal_over_it_comes_up() {
        let (mut app, _log, _pages) = app_with_pages(&[]);
        open_page(&mut app);
        press(&mut app, Modifiers::default(), "o");
        press(&mut app, ALT, "t");
        assert_eq!(app.prompt_mut(), None);
        press(&mut app, ALT, "t");
        assert_eq!(app.prompt_mut(), None);
    }

    #[test]
    fn a_search_is_typed_into_the_terminal_over_the_columns() {
        let (mut app, _log) = app_with_drop_down();
        press(&mut app, CMD, "f");
        app.prompt_mut().unwrap().push_str("foo");
        press(&mut app, ALT, "t");
        press(&mut app, ALT, "t");
        assert_eq!(app.prompt_mut(), None);
    }

    #[test]
    fn a_program_in_the_terminal_over_the_columns_opens_columns_beside_the_one_under_it() {
        let (mut app, _log) = app_with_drop_down();
        assert_eq!(ask(&mut app, 7, Wanted::Page(home())), Some(Answer::Opened));
        assert!(matches!(
            app.strip().items().nth(2),
            Some(Pane::Page { .. })
        ));
    }

    /// An app with the focus on a page of whose field the editor over it has the text "old", with what the test looks at.
    struct Editing {
        app: App,
        log: Shared<Log>,
        pages: Shared<PageLog>,
        clipboard: Shared<ClipboardLog>,
        editor: Shared<EditorLog>,
        page: PaneId,
    }

    fn beside_a_field() -> Editing {
        let (mut app, log, pages, clipboard) = app_with_clipboard(&[4]);
        let editor: Shared<EditorLog> = Rc::default();
        app.desktop.editor = Box::new(FakeEditor(Rc::clone(&editor)));
        open_page(&mut app);
        let (page, _) = pages.borrow().opened[0].clone();
        Editing {
            app,
            log,
            pages,
            clipboard,
            editor,
            page,
        }
    }

    fn editing() -> Editing {
        let mut editing = beside_a_field();
        editing.read(Some("old"));
        editing.log.borrow().sessions[1].set(Some(8));
        editing
    }

    impl Editing {
        /// Has the page answer what its field holds.
        fn read(&mut self, text: Option<&str>) {
            let text = text.map(str::to_owned);
            let pane = self.page;
            self.app.handle(AppEvent::FieldRead { pane, text });
        }

        /// Has the page answer whether the text it was given is in its field.
        fn answer(&mut self, taken: bool) {
            let pane = self.page;
            self.app.handle(AppEvent::FieldWritten { pane, taken });
        }

        /// Ends the editor after it saved `text`.
        fn end(&mut self, text: &str, failed: bool) {
            self.editor.borrow_mut().saved = text.to_owned();
            let (pane, _) = self.log.borrow().opened[1];
            end_session(&mut self.app, pane, SessionEnd::Exited { failed });
        }

        fn told(&mut self) -> Option<String> {
            let notice = self.app.notice_mut();
            notice.keep_up(Instant::now());
            notice.text().map(str::to_owned)
        }

        fn focused(&self) -> Option<PaneId> {
            self.app.workspace.focused().and_then(Pane::id)
        }
    }

    #[test]
    fn the_text_of_a_field_is_edited_over_the_page_and_put_back() {
        let mut editing = editing();
        assert_eq!(editing.editor.borrow().begun, ["old"]);
        let start = Start::Run {
            cwd: PathBuf::from("/home/me"),
            command: draft(1).command,
        };
        assert_eq!(last_start(&editing.log), Some(start));
        assert_eq!(editing.app.drop_down().and_then(Pane::session), Some(8));
        editing.end("new\n", false);
        assert_eq!(
            editing.pages.borrow().calls,
            [Call::WriteField("new".to_owned())]
        );
        assert_eq!(editing.focused(), Some(editing.page));
        editing.answer(true);
        assert_eq!(editing.editor.borrow().discarded, [draft(1)]);
        assert_eq!(editing.told(), None);
    }

    #[test]
    fn the_file_of_a_text_stays_until_the_page_has_taken_it() {
        let mut editing = editing();
        editing.end("new", false);
        assert_eq!(editing.editor.borrow().discarded, []);
    }

    #[test]
    fn a_text_left_as_it_was_is_not_put_in_the_field() {
        let mut editing = editing();
        editing.end("old\n", false);
        assert_eq!(editing.pages.borrow().calls, []);
        assert_eq!(editing.editor.borrow().discarded, [draft(1)]);
        assert_eq!(editing.told(), None);
    }

    #[test]
    fn an_editor_that_failed_changes_no_field_and_what_it_saved_stays_in_the_file() {
        let mut unchanged = editing();
        unchanged.end("old", true);
        let told = unchanged.told().unwrap();
        assert_eq!(told, "the editor failed, so the page keeps its text");
        assert_eq!(unchanged.editor.borrow().discarded, [draft(1)]);
        let mut changed = editing();
        changed.end("new", true);
        assert_eq!(changed.pages.borrow().calls, []);
        assert!(changed.told().unwrap().ends_with("is in /drafts/1"));
        assert_eq!(changed.editor.borrow().discarded, []);
    }

    #[test]
    fn a_text_that_cannot_be_read_back_is_told_of_and_its_file_left() {
        let mut editing = editing();
        editing.editor.borrow_mut().refusal = Some("no /drafts/1".to_owned());
        editing.end("new", false);
        assert_eq!(editing.pages.borrow().calls, []);
        assert_eq!(editing.told().as_deref(), Some("no /drafts/1"));
        assert_eq!(editing.editor.borrow().discarded, []);
    }

    #[test]
    fn a_text_whose_field_is_gone_goes_on_the_clipboard() {
        let mut closed = editing();
        let pane = closed.page;
        closed.app.handle(AppEvent::PageClosed { pane });
        closed.end("new", false);
        let mut replaced = editing();
        replaced.end("new", false);
        replaced.answer(false);
        for mut editing in [closed, replaced] {
            assert_eq!(editing.clipboard.borrow().copied, ["new"]);
            assert!(editing.told().unwrap().ends_with("on the clipboard"));
            assert_eq!(editing.editor.borrow().discarded, [draft(1)]);
        }
    }

    #[test]
    fn a_text_that_neither_the_page_nor_the_clipboard_takes_stays_in_its_file() {
        let mut editing = editing();
        editing.clipboard.borrow_mut().refuse_next = true;
        editing.end("new", false);
        editing.answer(false);
        assert!(editing.told().unwrap().ends_with("is in /drafts/1"));
        assert_eq!(editing.editor.borrow().discarded, []);
    }

    #[test]
    fn without_a_field_or_an_editor_the_user_is_told_why_nothing_happens() {
        let mut nowhere = beside_a_field();
        nowhere.read(None);
        let mut full = beside_a_field();
        full.editor.borrow_mut().refusal = Some("full".to_owned());
        full.read(Some("old"));
        let mut refused = beside_a_field();
        refused.log.borrow_mut().refuse_next_open = true;
        refused.read(Some("old"));
        assert_eq!(refused.editor.borrow().discarded, [draft(1)]);
        for (mut editing, why) in [
            (nowhere, "nothing that can be edited as text has the focus"),
            (full, "full"),
            (refused, "refused"),
        ] {
            assert!(editing.app.drop_down().is_none());
            let told = editing.told().unwrap();
            assert_eq!(told, format!("nothing is edited: {why}"));
        }
    }

    #[test]
    fn an_answer_that_comes_after_the_user_left_the_page_opens_nothing() {
        let mut editing = beside_a_field();
        press(&mut editing.app, ALT, "h");
        editing.read(Some("old"));
        assert!(editing.app.drop_down().is_none());
        assert_eq!(editing.told(), None);
    }

    #[test]
    fn alt_e_asks_the_page_for_the_text_of_its_field() {
        let mut editing = beside_a_field();
        press(&mut editing.app, ALT, "e");
        assert_eq!(editing.pages.borrow().calls, [Call::ReadField]);
    }

    #[test]
    fn an_editor_put_away_comes_up_again_instead_of_another() {
        let mut editing = editing();
        for key in ["e", "t"] {
            press(&mut editing.app, ALT, "t");
            assert!(editing.app.drop_down().is_none());
            press(&mut editing.app, ALT, key);
            assert_eq!(editing.app.drop_down().and_then(Pane::session), Some(8));
        }
        // Not even asked, as the page would take the field asked for last as the one the text goes to.
        assert_eq!(editing.pages.borrow().calls, []);
        assert_eq!(editing.editor.borrow().begun, ["old"]);
    }

    #[test]
    fn a_second_answer_of_the_page_does_not_open_a_second_editor() {
        let mut editing = editing();
        press(&mut editing.app, ALT, "t");
        editing.read(Some("old"));
        assert_eq!(editing.app.drop_down().and_then(Pane::session), Some(8));
        assert_eq!(editing.editor.borrow().begun, ["old"]);
    }

    #[test]
    fn the_shell_over_the_columns_goes_on_beside_the_editor() {
        let mut editing = beside_a_field();
        press(&mut editing.app, ALT, "t");
        editing.log.borrow().sessions[1].set(Some(7));
        press(&mut editing.app, ALT, "t");
        editing.read(Some("old"));
        editing.log.borrow().sessions[2].set(Some(8));
        press(&mut editing.app, CMD, "w");
        assert_eq!(editing.log.borrow().destroyed, [8]);
        press(&mut editing.app, ALT, "t");
        assert_eq!(editing.app.drop_down().and_then(Pane::session), Some(7));
    }

    #[test]
    fn closing_the_editor_gives_the_text_up() {
        let mut editing = editing();
        editing.editor.borrow_mut().saved = "new".to_owned();
        press(&mut editing.app, CMD, "w");
        assert_eq!(editing.pages.borrow().calls, []);
        assert_eq!(editing.editor.borrow().discarded, [draft(1)]);
        assert_eq!(editing.focused(), Some(editing.page));
    }
}
