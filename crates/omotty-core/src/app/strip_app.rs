//! The strip of one window as the app runs it: key presses, daemon events, and opening and closing columns.

mod closing;
mod dropping_down;
mod editing;
mod finding;
mod following;
mod keeping;
mod listening;
mod opening;
mod pointing;
mod requesting;
#[cfg(test)]
mod rig;
mod settling;
mod turning;

use std::collections::HashMap;
use std::fmt;

use closing::Kept;
use editing::{Edit, Written};
use keeping::{Keeper, Unopened};
use listening::Listener;
use opening::InPlace;
use requesting::Waiting;

use crate::app::closed_columns::ClosedColumns;
use crate::app::column_finder::ColumnFinder;
use crate::app::dashboard::{Dashboard, Row};
use crate::app::drop_down::Slot;
use crate::app::notice::Notice;
use crate::app::page_control::PageAsks;
use crate::app::pane::Pane;
use crate::app::restore::{self, Beginning};
use crate::app::terminal_control::{Pressed, TerminalKeyFailed};
use crate::app::workspace::Workspace;
use crate::domain::attention::Attention;
use crate::domain::axis::Axis;
use crate::domain::focus_trail::FocusTrail;
use crate::domain::font_size::{FontSize, FontSizeChange};
use crate::domain::key_input::{Key, reaches_program};
use crate::domain::key_stroke::{KeyCode, KeyStroke};
use crate::domain::pane_id::{PaneId, PaneIds};
use crate::domain::parked_sessions::ListedSession;
use crate::domain::program_status::StatusEvent;
use crate::domain::settings::Settings;
use crate::domain::strip::Strip;
use crate::domain::strip_keys::{Chord, ColumnNumber, StripAction};
use crate::domain::working_dir::Locality;
use crate::port::clipboard::Clipboard;
use crate::port::desktop::Desktop;
use crate::port::event::AppEvent;
use crate::port::pages::{FieldRequest, Pages};
use crate::port::strip_store::StripStore;
use crate::port::terminals::{Terminal, Terminals};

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

/// What a window can start from.
pub struct Past {
    /// Where the columns of earlier windows are kept, and those of this one from now on.
    pub store: Box<dyn StripStore>,
    /// The sessions the daemon has, or `None` when it could not be asked.
    pub sessions: Option<Vec<ListedSession>>,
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
    /// The programs that wait to hear of the terminals they asked for.
    waiting: Vec<Waiting>,
    clipboard: C,
    desktop: Desktop,
    attention: Attention,
    window_focused: bool,
    /// The axis the shape of the window asks for, whatever the user wants.
    window_axis: Axis,
    here: Locality,
    /// The columns by the names of their panes, of which the dashboard has none.
    trail: FocusTrail<Option<PaneId>>,
    finder: Option<ColumnFinder>,
    closed: ClosedColumns<Kept<T::Terminal, P::Page>>,
    /// The request for the text of a field that a page was sent last, from which the next is numbered.
    field_request: FieldRequest,
    /// The text of a page while the editor over the columns has it.
    edit: Option<Edit>,
    /// The texts that pages were given and have not answered for.
    written: Vec<Written>,
    keeper: Keeper,
    /// The pages that could not be opened again when the window started, in strip order.
    unopened: Vec<Unopened>,
    /// What the last press of each key went to that is not known to be up again.
    // By key rather than the last press alone, as Shift may go down while the one held goes on repeating.
    pressed: HashMap<KeyCode, Listener>,
}

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Opens a strip of the columns that earlier windows left behind in `past`, or of the dashboard and one new terminal when there are none.
    ///
    /// Reported directories are shortened against `here`, whose home directory is where a new shell starts unless a terminal has focus.
    /// What is copied out of a terminal goes on `clipboard`, and `desktop` is what the app reaches outside its window.
    ///
    /// Hands back what the user is to be told of what did not come back or cannot be kept.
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
            window_axis: Axis::Horizontal,
            settings,
            dashboard: Dashboard::default(),
            notice: Notice::default(),
            terminals,
            ids: PaneIds::default(),
            requested: Vec::new(),
            waiting: Vec::new(),
            clipboard,
            desktop,
            attention: Attention::default(),
            window_focused: false,
            here,
            trail: FocusTrail::default(),
            finder: None,
            closed: ClosedColumns::default(),
            field_request: FieldRequest::default(),
            edit: None,
            written: Vec::new(),
            keeper: Keeper::over(store),
            unopened: Vec::new(),
            pressed: HashMap::new(),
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
        // Not left to the first call from outside, as a page may bring the app down before that and has to be known by then as one that had not settled.
        problems.extend(app.keep_columns().err());
        Ok((app, problems))
    }

    /// Hands a key press to the strip when `chord` is a strip chord, and to the focused pane otherwise.
    ///
    /// `chord` is the press read without the modifiers' effect on the key, or `None` when no chord names the key; a terminal receives `stroke` unless copy mode claims it, a page unless its keys claim it.
    /// The notice over the window goes away with the press.
    /// A key held on goes only where its press went, and does nothing once the keys go elsewhere.
    ///
    /// # Errors
    /// Fails when the press asks for a column that cannot be opened, leaving the strip as it was, or for a copy or paste the clipboard or the terminal refuses.
    pub fn key(&mut self, chord: Option<Chord<'_>>, stroke: &KeyStroke) -> KeyResult<T, P, C> {
        if self.is_left_over(chord, stroke) {
            return Ok(Flow::Continue);
        }
        if !stroke.repeat {
            self.note_press(chord, stroke);
        }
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
        self.pressed.remove(&stroke.code);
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

    /// Focuses the column named `pane`, putting away the terminal over the columns, or brings up the terminal over the columns that has that name, or stays put when none does.
    pub fn focus_pane(&mut self, pane: PaneId) {
        let named = |item: &PaneOf<T, P>| item.id() == Some(pane);
        if !self.workspace.focus_where(named) {
            let drop_down = self.workspace.drop_down_mut();
            if let Some(slot) = drop_down.slot_where(named) {
                drop_down.bring_up(slot);
            }
        }
        self.follow_focus();
    }

    /// Acts on the prompt open over the pane that has the keys and closes it; nothing happens when no prompt is open.
    pub fn submit_prompt(&mut self)
    where
        P::Error: fmt::Display,
    {
        match self.workspace.focused_mut() {
            Some(Pane::Page { view, control, .. }) => {
                if let PageAsks::Replace(url) = control.submit(view.as_ref())
                    && let Err(err) = self.replace_focused_page(url)
                {
                    self.notice
                        .tell_soon(format!("the page could not be opened: {err:#}"));
                }
            }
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

    /// Keeps up with what `event` reports.
    pub fn handle(&mut self, event: AppEvent) -> Flow
    where
        T::Error: fmt::Display,
        P::Error: fmt::Display,
    {
        match event {
            AppEvent::Redraw => Flow::Continue,
            AppEvent::SessionEnded { pane, end } => self.session_ended(pane, end),
            AppEvent::HistoryRead { pane } => {
                if let Some(Pane::Terminal { view, control, .. }) = self.pane_mut(pane) {
                    control.history_read(view.as_mut());
                }
                Flow::Continue
            }
            AppEvent::HistoryKept {
                pane,
                session,
                read,
            } => {
                self.history_kept(pane, session, read);
                Flow::Continue
            }
            AppEvent::ProgramCopied { pane, text } => {
                self.copy_for_program(pane, &text);
                Flow::Continue
            }
            AppEvent::Status(StatusEvent::Changed {
                session,
                records,
                at,
            }) => {
                self.status_changed(session, records, at);
                Flow::Continue
            }
            AppEvent::Status(StatusEvent::Unavailable(reason)) => {
                self.dashboard.set_unavailable(Some(reason));
                Flow::Continue
            }
            AppEvent::Status(StatusEvent::Available { held, at }) => {
                self.dashboard.set_unavailable(None);
                self.statuses_listed(held, at);
                Flow::Continue
            }
            AppEvent::ProgramNotified {
                session,
                title,
                body,
                at,
            } => {
                self.program_notified(session, title.as_deref(), &body, at);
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
            AppEvent::FieldRead {
                pane,
                request,
                text,
            } => {
                self.field_read(pane, request, text);
                Flow::Continue
            }
            AppEvent::FieldWritten { request, outcome } => {
                self.field_written(request, outcome);
                Flow::Continue
            }
            AppEvent::PageRequested { opener } => {
                self.open_requested_page(opener);
                Flow::Continue
            }
            AppEvent::ColumnRequested(request) => {
                self.column_requested(request);
                Flow::Continue
            }
            AppEvent::PageClosed { pane } => self.page_closed(pane),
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

    /// The window title for the focused pane.
    pub fn title(&self) -> String {
        self.workspace.title(Pane::facts)
    }

    /// Lists the terminals on the dashboard as they are now, in the columns and over them.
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

    /// The panes in strip order for painting, with the dashboard state the dashboard column shows.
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

    fn press(&mut self, chord: Option<Chord<'_>>, stroke: &KeyStroke) -> KeyResult<T, P, C> {
        if self.finder.is_some() {
            self.press_in_finder(chord, stroke);
            return Ok(Flow::Continue);
        }
        if let Some(action) = self.strip_action(chord) {
            return self.apply(action);
        }
        let mut typed_into = None;
        let mut reopen = None;
        let mut gives_edit_up = false;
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
                    chord,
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
                        if stroke.input.key == Key::Escape && origin.cut_off(control).is_some() {
                            gives_edit_up = origin.edits;
                            reopen = (!origin.edits).then_some(InPlace::Shell);
                        }
                        None
                    }
                    Pressed::CopyMode => {
                        // The pointer may start copy mode again while the key that left it is still held, which then must not act there.
                        if control.reading().is_none() {
                            self.pressed.remove(&stroke.code);
                        }
                        None
                    }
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
            // The new session may be lost as well while the key is still held, which then must not answer that.
            self.pressed.remove(&stroke.code);
            self.reopen_focused(in_place).map_err(KeyFailed::Terminal)?;
        }
        if gives_edit_up {
            self.give_edit_up();
        }
        if let Some(url) = follow {
            self.open_page(url).map_err(KeyFailed::Page)?;
        }
        match asks {
            PageAsks::Nothing => {}
            PageAsks::EditField => self.edit_field(),
            PageAsks::Replace(url) => {
                // The page may stay when no other can be opened, and a key still held must not try that over and over.
                self.pressed.remove(&stroke.code);
                self.replace_focused_page(url).map_err(KeyFailed::Page)?;
            }
        }
        if let Some(picked) = picked {
            self.focus_pane(picked);
        }
        Ok(Flow::Continue)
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

    /// Does what a chord of the strip asks for.
    ///
    /// The terminal over the columns goes out of the way of what happens among them, which it would hide, but stays when nothing does.
    fn apply(&mut self, action: StripAction) -> KeyResult<T, P, C> {
        match action {
            StripAction::Focus(side) => self.step_towards(side, Strip::focus_neighbour),
            StripAction::Move(side) => self.step_towards(side, Strip::move_focused),
            StripAction::CycleShare => {
                self.workspace.strip_mut().cycle_share();
                self.workspace.drop_down_mut().put_away();
            }
            StripAction::Open => self
                .open_new_terminal(self.new_shell_directory())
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
        let columns = self.workspace.strip().items();
        let numbered = columns.filter_map(Pane::id).nth(number.index());
        if let Some(numbered) = numbered {
            self.workspace
                .focus_where(|pane| pane.id() == Some(numbered));
        }
    }

    fn change_font_size(&mut self, change: FontSizeChange) {
        let font_size = self.font_size.changed(change);
        if font_size == self.font_size {
            return;
        }
        self.font_size = font_size;
        for pane in self.panes_going_on_mut() {
            if let Pane::Terminal { view, control, .. } = pane {
                view.set_font_size(font_size);
                // Left, as the picture copy mode points into went with the old size.
                control.leave();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Instant;

    use crate::app::fake_clipboard::{FakeClipboard, Unreachable};
    use crate::app::fake_default_browser::FakeDefaultBrowser;
    use crate::app::fake_page::{Call, FakePages, PageLog, rect, release};
    use crate::app::fake_strip_store::left_behind;
    use crate::app::strip_app::rig::{
        ALT, ALT_SHIFT, CMD, FakeTerminals, app_with, app_with_clipboard, app_with_pages, ask,
        chord, desktop, enter_copy_mode, focus_dashboard, focused_hints_open, font_sizes, here,
        home, in_copy_mode, latest_request, open_hints, open_page, page_states, press,
        report_status, run_make, settings, shown_state, stroke, typed,
    };
    use crate::app::workspace::APP_TITLE;
    use crate::domain::geometry::Point;
    use crate::domain::key_input::KeyInput;
    use crate::domain::screen_text::tests::{hard, screen};
    use crate::domain::settings::KeyPlace;
    use crate::domain::strip_keys::Modifiers;
    use crate::domain::working_dir::CwdChange;
    use crate::port::column_request::Wanted;
    use crate::port::pages::Scroll;
    use crate::port::terminals::History;

    use super::*;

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
        assert!(control.copy_mode().unwrap().miss().is_some());
    }

    #[test]
    fn text_is_taken_by_a_prompt_or_the_finder_for_as_long_as_it_is_open() {
        // Looking for a column, for text in a terminal, and for text on a page.
        for (on_a_page, opened_by) in [
            (false, (ALT, "g")),
            (false, (CMD, "f")),
            (true, (Modifiers::default(), "/")),
        ] {
            let (mut app, _log, _pages) = app_with_pages(&[]);
            if on_a_page {
                open_page(&mut app);
            }
            assert!(!app.takes_text(), "{opened_by:?}");
            press(&mut app, opened_by.0, opened_by.1);
            assert!(app.takes_text(), "{opened_by:?}");
            app.dismiss_finder();
            app.dismiss_prompt();
            assert!(!app.takes_text(), "{opened_by:?}");
        }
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
    fn a_key_held_with_option_runs_copy_mode_though_option_has_it_type_another_character() {
        let (mut app, log, _pages, clipboard) = app_with_clipboard(&[]);
        let keys = &mut app.settings.keys;
        keys.set(KeyPlace::CopyMode, "alt+w", "next-word").unwrap();
        enter_copy_mode(&mut app, &log);
        let input = KeyInput {
            modifiers: ALT,
            ..typed("∑")
        };
        let pressed = app.key(Some(chord(ALT, "w")), &stroke(input));
        assert_eq!(pressed, Ok(Flow::Continue));
        for key in ["v", "e", "y"] {
            press(&mut app, Modifiers::default(), key);
        }
        assert_eq!(clipboard.borrow().copied, vec!["world".to_owned()]);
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
    fn a_link_picked_in_a_terminal_opens_a_page_after_it() {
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
}
