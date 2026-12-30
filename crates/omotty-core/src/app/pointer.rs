//! What the pointer is on in the strip as it was painted last, and where a press, a release or a move of it goes.

use std::time::{Duration, Instant};

use crate::app::strip_app::StripApp;
use crate::app::terminal_control::{SelectStep, Spot, Wheel};
use crate::domain::cell_grid::CellGrid;
use crate::domain::click_streak::{Click, ClickStreak};
use crate::domain::geometry::{Point, Rect};
use crate::domain::mouse_report::MouseAction;
use crate::domain::pane_id::PaneId;
use crate::domain::pointer::{HeldButtons, PointerButton};
use crate::domain::screen_text::Position;
use crate::domain::strip_keys::Modifiers;
use crate::domain::wheel::Turn;
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::terminals::Terminals;

/// How long a selection held beyond the edge of a terminal waits before it scrolls the terminal on.
const SCROLL_INTERVAL: Duration = Duration::from_millis(50);

/// Where the last paint put one column, in device pixels of the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Area {
    /// The whole column.
    pub column: Rect,
    /// What the column shows.
    pub shows: Shows,
}

/// What one column shows, and where, in device pixels of the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Shows {
    /// A terminal.
    Terminal {
        /// Names the column.
        pane: PaneId,
        /// Where its cells are.
        grid: CellGrid,
    },
    /// The dashboard.
    Dashboard {
        /// The rows, each with the column it stands for.
        rows: Vec<(PaneId, Rect)>,
    },
    /// A page.
    Page {
        /// Names the column.
        pane: PaneId,
        /// The page itself.
        page: Rect,
    },
}

/// A place on a page that is to hear of the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OnPage {
    /// Names the column of the page.
    pub pane: PaneId,
    /// Where the pointer is, from the top-left corner of the page.
    pub at: Point,
}

/// What came of something the user did with the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    /// The page there is to hear of it.
    Page(OnPage),
    /// The strip took it, and may have to be painted anew.
    Strip,
    /// Nothing.
    Nothing,
}

impl From<Option<OnPage>> for Outcome {
    fn from(on_page: Option<OnPage>) -> Self {
        on_page.map_or(Self::Nothing, Self::Page)
    }
}

/// A terminal the pointer is on, or was when a button went down.
#[derive(Debug, Clone, Copy, PartialEq)]
struct OnTerminal {
    /// Names the column.
    pane: PaneId,
    /// Where the cells were then.
    // The program waits for the release even when the terminal is out of view by then and has no cells to go by.
    grid: CellGrid,
    /// How far the strip had carried the terminal by then since the first of the clicks in a row, which the pointer is taken to have gone along with.
    carried: Point,
}

impl OnTerminal {
    fn new(pane: PaneId, grid: CellGrid) -> Self {
        Self {
            pane,
            grid,
            carried: Point { x: 0.0, y: 0.0 },
        }
    }

    /// The same place on the same terminal now that its cells are at `grid`, or nothing when it has other cells by now.
    fn carried_to(self, grid: CellGrid) -> Option<Self> {
        let moved = CellGrid {
            origin: grid.origin,
            ..self.grid
        };
        (grid == moved).then(|| Self {
            grid,
            carried: self.carried + (grid.origin - self.grid.origin),
            ..self
        })
    }

    /// The place on it of the pointer at `at` of the window.
    fn spot(self, at: Point) -> Spot {
        Spot {
            at: at + self.carried,
            grid: self.grid,
        }
    }
}

/// The column of a page the pointer is on, or was when a button went down.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ColumnOfPage {
    /// Names the column.
    pane: PaneId,
    /// Where the page itself was then.
    // It waits for the release as a program does, also when it is out of view by then.
    page: Rect,
}

impl ColumnOfPage {
    /// The point of the page nearest to the pointer at `at` of the window.
    fn nearest(self, at: Point) -> OnPage {
        OnPage {
            pane: self.pane,
            at: nearest_on_page(self.page, at),
        }
    }
}

/// What a press is on.
#[derive(Debug, Clone, Copy)]
enum Target {
    Terminal(OnTerminal),
    Page(ColumnOfPage),
    /// The row of the dashboard that stands for a column.
    Row {
        /// Names the column.
        pane: PaneId,
        /// Where the row was then.
        rect: Rect,
    },
    /// The dashboard beside its rows.
    Dashboard,
}

impl Target {
    /// How far the next click has to stay from one on this to go on from it, which is nowhere on what tells no double clicks.
    fn click_reach(self) -> f64 {
        match self {
            Self::Terminal(on) => on.grid.click_reach(),
            Self::Row { rect, .. } => rect.height / 2.0,
            Self::Page(_) | Self::Dashboard => 0.0,
        }
    }
}

/// What took the press of a button, and hears of the pointer until that is let go.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Holder {
    /// The page in a column.
    Page(ColumnOfPage),
    /// The program in a terminal.
    Program(OnTerminal),
    /// The selection made in a terminal.
    Selection(OnTerminal),
}

impl Holder {
    fn pane(self) -> PaneId {
        match self {
            Self::Page(on) => on.pane,
            Self::Program(on) | Self::Selection(on) => on.pane,
        }
    }
}

/// The pointer over the strip of one window.
#[derive(Debug)]
pub struct Pointer {
    /// Where it is in the window.
    at: Point,
    /// The columns in view.
    areas: Vec<Area>,
    /// The prompt over them, which has the pointer to itself.
    prompt: Option<Rect>,
    held: HeldButtons<Holder>,
    /// The cell a program heard last that the pointer is on.
    told: Option<(PaneId, Position)>,
    clicks: ClickStreak<Target>,
    /// When the terminal scrolls on under a selection held beyond its edge.
    scrolls_at: Option<Instant>,
    /// How many lines a notch of the wheel scrolls a terminal.
    lines_per_notch: f64,
}

impl Pointer {
    /// A pointer whose wheel scrolls a terminal by `lines_per_notch` a notch.
    pub fn new(lines_per_notch: f64) -> Self {
        Self {
            at: Point { x: 0.0, y: 0.0 },
            areas: Vec::new(),
            prompt: None,
            held: HeldButtons::default(),
            told: None,
            clicks: ClickStreak::default(),
            scrolls_at: None,
            lines_per_notch,
        }
    }

    /// Notes what the strip was painted as, with an area for every column in view, and where the `prompt` over them is, if one is open.
    pub fn painted(&mut self, areas: Vec<Area>, prompt: Option<Rect>) {
        self.areas = areas;
        self.prompt = prompt;
    }

    /// Forgets the buttons pressed on the columns for which `open` says no.
    pub fn forget_closed(&mut self, mut open: impl FnMut(PaneId) -> bool) {
        self.held.retain(|holder| open(holder.pane()));
    }

    /// Whether something in the strip keeps the pointer because a button pressed on it is still held.
    pub fn is_held(&self) -> bool {
        self.held.first().is_some()
    }

    /// Moves the pointer to `at`, which the page or the program under it hears of, or the one a held button was pressed on wherever the pointer is.
    ///
    /// With the left button held over a terminal whose program does not have the pointer, it selects text.
    /// A program hears of it only once the pointer is on another cell.
    pub fn moved<T: Terminals, P: Pages, C: Clipboard>(
        &mut self,
        app: &mut StripApp<T, P, C>,
        at: Point,
        modifiers: Modifiers,
    ) -> Outcome {
        self.at = at;
        let (held, on) = match self.held.first() {
            Some((_, &Holder::Page(on))) => {
                return self.page(on.pane).map(|on| on.nearest(self.at)).into();
            }
            Some((button, &Holder::Program(on))) => (Some(button), on),
            Some((_, &Holder::Selection(on))) => {
                let Some(spot) = self.spot(on) else {
                    return Outcome::Nothing;
                };
                let outcome = select(app, on.pane, SelectStep::Drag(spot));
                // A press that became a drag was no click for the next one to go on from.
                if outcome == Outcome::Strip {
                    self.clicks = ClickStreak::default();
                }
                return outcome;
            }
            None => match self.target() {
                Some(Target::Terminal(on)) if app.program_has_pointer(on.pane, modifiers) => {
                    (None, on)
                }
                _ => {
                    self.told = None;
                    return self.under().into();
                }
            },
        };
        if let Some(spot) = self.spot(on)
            && self.told != Some((on.pane, spot.cell()))
        {
            self.report(app, on.pane, MouseAction::Move { held }, modifiers, spot);
        }
        Outcome::Nothing
    }

    /// Presses `button`, which focuses the column under the pointer and which a page there hears of, or a program that asked for the mouse.
    ///
    /// Over any other terminal the left button starts to select text, a double click selects a word and a triple click a row.
    /// On a row of the dashboard the left button selects the row, and a double click focuses the column the row stands for.
    /// A click that goes on from the one before is on what that one was on, wherever the strip has carried it since.
    /// While another button is held, the press goes where the press of that one went, or nowhere while the page or the program it went to is out of view.
    pub fn press<T: Terminals, P: Pages, C: Clipboard>(
        &mut self,
        app: &mut StripApp<T, P, C>,
        button: PointerButton,
        modifiers: Modifiers,
        now: Instant,
    ) -> Outcome {
        let pressed = MouseAction::Press(button);
        if let Some((_, &holder)) = self.held.first() {
            let is_in_view = match holder {
                Holder::Page(on) => self.page(on.pane).is_some(),
                Holder::Program(on) => self.grid(on.pane).is_some(),
                Holder::Selection(_) => true,
            };
            // Not held either, as the page or the program would then hear of the release alone.
            if !is_in_view {
                return Outcome::Nothing;
            }
            self.held.press(button, holder);
            return self.tell(app, holder, pressed, modifiers);
        }
        let goes_on = (button == PointerButton::Left)
            .then(|| self.clicked_before(now))
            .flatten();
        let first = || Some((self.target()?, self.at, 1));
        let Some((on, first_at, count)) = goes_on.or_else(first) else {
            return Outcome::Nothing;
        };
        if button == PointerButton::Left {
            self.clicks.note(Click {
                on,
                at: first_at,
                reach: on.click_reach(),
                when: now,
                count,
            });
        }
        match on {
            Target::Terminal(on) => {
                app.focus_pane(on.pane);
                if app.program_has_pointer(on.pane, modifiers) {
                    self.held.press(button, Holder::Program(on));
                    self.report(app, on.pane, pressed, modifiers, on.spot(self.at));
                } else if button == PointerButton::Left {
                    self.held.press(button, Holder::Selection(on));
                    let press = SelectStep::Press {
                        // Where the first of the clicks was, as the pointer may have slipped onto another row since.
                        spot: on.spot(first_at),
                        clicks: count,
                    };
                    select(app, on.pane, press);
                }
            }
            Target::Page(on) => {
                app.focus_pane(on.pane);
                if let Some(on_page) = self.under() {
                    self.held.press(button, Holder::Page(on));
                    return Outcome::Page(on_page);
                }
            }
            Target::Dashboard => app.focus_dashboard(),
            Target::Row { pane, .. } => {
                app.focus_dashboard();
                if button == PointerButton::Left {
                    app.select_on_dashboard(pane);
                    // A double click rather than a click on the row selected already, because one is selected before anybody has clicked.
                    if count == 2 {
                        app.focus_pane(pane);
                    }
                }
            }
        }
        Outcome::Strip
    }

    /// What a click made now is on because it goes on from the one before, where the first of them was, and how many there are in a row with it.
    fn clicked_before(&self, now: Instant) -> Option<(Target, Point, u32)> {
        if self.is_on_prompt() {
            return None;
        }
        let last = self.clicks.before(now)?;
        let on = match last.on {
            Target::Terminal(on) if last.is_near(self.at) => {
                Target::Terminal(on.carried_to(self.grid(on.pane)?)?)
            }
            Target::Row { pane, rect } => {
                let row = self.row(pane)?;
                // While the row is where it was, a pointer beside it is on another one, however near.
                let carried_off = row != rect && last.is_near(self.at);
                (row.contains(self.at) || carried_off).then_some(last.on)?
            }
            _ => return None,
        };
        Some((on, last.at, last.count + 1))
    }

    /// Scrolls the terminal text is being selected in, as long as the pointer is held above or below its cells, by as many rows as it is away from them.
    ///
    /// To be called whenever something happened and again at [`Self::until`].
    pub fn tick<T: Terminals, P: Pages, C: Clipboard>(
        &mut self,
        app: &mut StripApp<T, P, C>,
        now: Instant,
    ) -> Outcome {
        let Some((pane, step)) = self.scroll_step() else {
            self.scrolls_at = None;
            return Outcome::Nothing;
        };
        if self.scrolls_at.is_some_and(|at| now < at) {
            return Outcome::Nothing;
        }
        self.scrolls_at = Some(now + SCROLL_INTERVAL);
        select(app, pane, step)
    }

    /// When [`Self::tick`] has something to do again without anything else happening, if at all.
    pub fn until(&self) -> Option<Instant> {
        self.scrolls_at
    }

    /// The step that scrolls the terminal text is being selected in, or nothing while the pointer is level with its cells.
    fn scroll_step(&self) -> Option<(PaneId, SelectStep)> {
        let Some((_, &Holder::Selection(on))) = self.held.first() else {
            return None;
        };
        let spot = self.spot(on)?;
        (spot.rows_beyond() != 0).then_some((on.pane, SelectStep::Scroll(spot)))
    }

    /// Lets go of `button`, which the page or the program its press went to hears of wherever the pointer is, and nobody when its press reached none.
    pub fn release<T: Terminals, P: Pages, C: Clipboard>(
        &mut self,
        app: &mut StripApp<T, P, C>,
        button: PointerButton,
        modifiers: Modifiers,
    ) -> Outcome {
        match self.held.release(button) {
            Some(holder) => self.tell(app, holder, MouseAction::Release(button), modifiers),
            None => Outcome::Nothing,
        }
    }

    /// Has `holder` hear of a button.
    fn tell<T: Terminals, P: Pages, C: Clipboard>(
        &mut self,
        app: &mut StripApp<T, P, C>,
        holder: Holder,
        action: MouseAction,
        modifiers: Modifiers,
    ) -> Outcome {
        match holder {
            Holder::Page(on) => Outcome::Page(self.page(on.pane).unwrap_or(on).nearest(self.at)),
            Holder::Program(on) => {
                let spot = self.spot(on).unwrap_or(on.spot(self.at));
                self.report(app, on.pane, action, modifiers, spot);
                Outcome::Nothing
            }
            Holder::Selection(on) if action == MouseAction::Release(PointerButton::Left) => {
                select(app, on.pane, SelectStep::Release)
            }
            Holder::Selection(_) => Outcome::Nothing,
        }
    }

    /// Tells the program in `pane` what the mouse did at `spot`.
    fn report<T: Terminals, P: Pages, C: Clipboard>(
        &mut self,
        app: &mut StripApp<T, P, C>,
        pane: PaneId,
        action: MouseAction,
        modifiers: Modifiers,
        spot: Spot,
    ) {
        self.told = Some((pane, spot.cell()));
        app.report_mouse(pane, action, modifiers, spot);
    }

    /// Turns the wheel over the column under the pointer, which scrolls a terminal, and which a page is to hear of.
    pub fn wheel<T: Terminals, P: Pages, C: Clipboard>(
        &self,
        app: &mut StripApp<T, P, C>,
        turn: Turn,
        modifiers: Modifiers,
    ) -> Outcome {
        if let Some(on_page) = self.under() {
            return Outcome::Page(on_page);
        }
        let Some(&Shows::Terminal { pane, grid }) = self.area().map(|area| &area.shows) else {
            return Outcome::Nothing;
        };
        let wheel = Wheel {
            turn,
            lines_per_notch: self.lines_per_notch,
            modifiers,
            spot: Spot { at: self.at, grid },
        };
        if app.wheel_on_terminal(pane, wheel) {
            Outcome::Strip
        } else {
            Outcome::Nothing
        }
    }

    /// Whether the pointer is on the prompt, which hides the columns from it.
    fn is_on_prompt(&self) -> bool {
        self.prompt.is_some_and(|prompt| prompt.contains(self.at))
    }

    /// The column under the pointer, or nothing while the prompt is.
    fn area(&self) -> Option<&Area> {
        if self.is_on_prompt() {
            return None;
        }
        self.areas.iter().find(|area| area.column.contains(self.at))
    }

    /// What a press is on where the pointer is.
    fn target(&self) -> Option<Target> {
        Some(match &self.area()?.shows {
            &Shows::Terminal { pane, grid } => Target::Terminal(OnTerminal::new(pane, grid)),
            &Shows::Page { pane, page } => Target::Page(ColumnOfPage { pane, page }),
            Shows::Dashboard { rows } => rows.iter().find(|(_, row)| row.contains(self.at)).map_or(
                Target::Dashboard,
                |&(pane, rect)| Target::Row { pane, rect },
            ),
        })
    }

    /// Where the row of the dashboard is that stands for the column `pane`, or nothing while that is out of view.
    fn row(&self, pane: PaneId) -> Option<Rect> {
        self.areas
            .iter()
            .find_map(|area| match &area.shows {
                Shows::Dashboard { rows } => rows.iter().find(|&&(id, _)| id == pane),
                _ => None,
            })
            .map(|&(_, rect)| rect)
    }

    /// The page under the pointer.
    fn under(&self) -> Option<OnPage> {
        let Shows::Page { pane, page } = self.area()?.shows else {
            return None;
        };
        page.contains(self.at).then(|| OnPage {
            pane,
            at: relative_to(page, self.at),
        })
    }

    /// Where the pointer is on a terminal, or nothing while that is out of view.
    fn spot(&self, on: OnTerminal) -> Option<Spot> {
        let grid = self.grid(on.pane)?;
        Some(OnTerminal { grid, ..on }.spot(self.at))
    }

    /// Where the cells of the terminal in `pane` are, or nothing while that is out of view.
    fn grid(&self, pane: PaneId) -> Option<CellGrid> {
        self.areas.iter().find_map(|area| match area.shows {
            Shows::Terminal { pane: id, grid } if id == pane => Some(grid),
            _ => None,
        })
    }

    /// The page in `pane` where it is now, or nothing while that is out of view.
    fn page(&self, pane: PaneId) -> Option<ColumnOfPage> {
        self.areas.iter().find_map(|area| match area.shows {
            Shows::Page { pane: id, page } if id == pane => Some(ColumnOfPage { pane, page }),
            _ => None,
        })
    }
}

/// Takes `step` towards a selection on the terminal in `pane`.
fn select<T: Terminals, P: Pages, C: Clipboard>(
    app: &mut StripApp<T, P, C>,
    pane: PaneId,
    step: SelectStep,
) -> Outcome {
    if app.select_on_terminal(pane, step) {
        Outcome::Strip
    } else {
        Outcome::Nothing
    }
}

/// `at` relative to the top-left corner of `rect`.
fn relative_to(rect: Rect, at: Point) -> Point {
    Point {
        x: at.x - rect.left,
        y: at.y - rect.top,
    }
}

/// `at` relative to the top-left corner of `page`, moved onto the page and at least one pixel inside its far edges.
// The true position is not told instead, because an engine drops a release whose point hits nothing in the page.
fn nearest_on_page(page: Rect, at: Point) -> Point {
    let last = |side: f64| (side - 1.0).max(0.0);
    let local = relative_to(page, at);
    Point {
        x: local.x.clamp(0.0, last(page.width)),
        y: local.y.clamp(0.0, last(page.height)),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::app::fake_clipboard::FakeClipboard;
    use crate::app::fake_default_browser::FakeDefaultBrowser;
    use crate::app::fake_editor::FakeEditor;
    use crate::app::fake_notifier::FakeNotifier;
    use crate::app::fake_page::{FakePages, PageLog};
    use crate::app::fake_strip_store::left_behind;
    use crate::app::fake_terminals::{Call, FakeTerminals, TerminalLog};
    use crate::app::pane::Pane;
    use crate::app::strip_app::Flow;
    use crate::app::terminal_control::Reading;
    use crate::domain::copy_mode::CopyMode;
    use crate::domain::key_input::{Key, KeyInput};
    use crate::domain::key_stroke::{Code, KeyCode, KeyStroke};
    use crate::domain::mouse_report::MouseReport;
    use crate::domain::screen_text::tests::{at, hard, screen};
    use crate::domain::scroll::Scroll;
    use crate::domain::settings::Settings;
    use crate::domain::strip_keys::{ALT, Chord, SHIFT};
    use crate::domain::working_dir::Locality;
    use crate::port::desktop::Desktop;
    use crate::port::event::AppEvent;
    use crate::port::pages::Url;
    use crate::port::terminals::{History, Lost, Modes, PagerKey, SessionEnd};
    use PointerButton::{Left, Right};

    /// A strip of the dashboard, two terminals and a page, each 100 pixels wide and right of the one before, with the pointer over it.
    struct Rig {
        app: StripApp<FakeTerminals, FakePages, FakeClipboard>,
        pointer: Pointer,
        log: Rc<RefCell<TerminalLog>>,
        terminals: [PaneId; 2],
        page: PaneId,
        now: Instant,
        modifiers: Modifiers,
    }

    /// The cells of a terminal whose text starts at `left`, two pixels below the top.
    fn grid(left: f64) -> CellGrid {
        CellGrid {
            origin: point(left, 2.0),
            cell_width: 10.0,
            cell_height: 20.0,
            rows: 4,
            cols: 9,
        }
    }

    const DASHBOARD: f64 = 50.0;
    const FIRST: f64 = 150.0;
    const SECOND: f64 = 250.0;
    const PAGE: f64 = 350.0;

    fn rig() -> Rig {
        let log = Rc::new(RefCell::new(TerminalLog::default()));
        let pages = Rc::new(RefCell::new(PageLog::default()));
        let (mut app, _) = StripApp::start(
            FakeTerminals(Rc::clone(&log)),
            FakePages(Rc::clone(&pages)),
            FakeClipboard(Rc::default()),
            Desktop {
                browser: Box::new(FakeDefaultBrowser::default()),
                notifier: Box::new(FakeNotifier::default()),
                editor: Box::new(FakeEditor::default()),
            },
            Settings::default(),
            Locality {
                home: None,
                host: "box".to_owned(),
            },
            left_behind(&[1, 2]),
        )
        .unwrap_or_else(|_| panic!("the fake opens every terminal"));
        let home = Url::parse("https://example.test/").unwrap();
        app.open_page(home).unwrap();
        let terminals = [log.borrow().opened[0], log.borrow().opened[1]];
        let page = pages.borrow().opened[0].0;
        let mut rig = Rig {
            app,
            pointer: Pointer::new(3.0),
            log,
            terminals,
            page,
            now: Instant::now(),
            modifiers: Modifiers::default(),
        };
        rig.app.list_columns_on_the_dashboard();
        rig.paint(None);
        rig
    }

    impl Rig {
        /// Puts four columns side by side, with the prompt over them at `prompt`.
        fn paint(&mut self, prompt: Option<Rect>) {
            let column = |index: u8| rect(100.0 * f64::from(index), 0.0, 100.0, 100.0);
            let [first, second] = self.terminals;
            let shown = [
                Shows::Dashboard {
                    rows: vec![
                        (first, rect(0.0, 20.0, 100.0, 20.0)),
                        (second, rect(0.0, 40.0, 100.0, 20.0)),
                    ],
                },
                Shows::Terminal {
                    pane: first,
                    grid: grid(102.0),
                },
                Shows::Terminal {
                    pane: second,
                    grid: grid(202.0),
                },
                Shows::Page {
                    pane: self.page,
                    page: rect(302.0, 2.0, 96.0, 96.0),
                },
            ];
            let areas = (0..).zip(shown).map(|(index, shows)| Area {
                column: column(index),
                shows,
            });
            self.pointer.painted(areas.collect(), prompt);
        }

        fn press_at(&mut self, x: f64, y: f64, button: PointerButton) -> Outcome {
            self.move_to(x, y);
            self.press(button)
        }

        fn move_to(&mut self, x: f64, y: f64) -> Outcome {
            self.pointer
                .moved(&mut self.app, point(x, y), self.modifiers)
        }

        fn press(&mut self, button: PointerButton) -> Outcome {
            self.pointer
                .press(&mut self.app, button, self.modifiers, self.now)
        }

        fn release(&mut self, button: PointerButton) -> Outcome {
            self.pointer.release(&mut self.app, button, self.modifiers)
        }

        fn wheel_at(&mut self, x: f64, turn: Turn) -> Outcome {
            self.move_to(x, 50.0);
            self.pointer.wheel(&mut self.app, turn, self.modifiers)
        }

        /// Presses the key typing `text` with `modifiers`.
        fn key(&mut self, text: &str, modifiers: Modifiers) {
            let stroke = KeyStroke {
                input: KeyInput {
                    key: Key::Character(text.to_owned()),
                    text: Some(text.to_owned()),
                    modifiers,
                },
                code: KeyCode(1),
                position: Code::Unidentified,
                pressed: true,
                repeat: false,
            };
            let chord = Chord::new(modifiers, text);
            assert_eq!(self.app.key(Some(chord), &stroke), Ok(Flow::Continue));
        }

        /// What the terminals were asked to do.
        fn calls(&self) -> Vec<Call> {
            let calls = &self.log.borrow().calls;
            calls.iter().map(|(_, call)| call.clone()).collect()
        }

        /// What the terminal `index` is read with, if with anything.
        fn reading(&self, index: usize) -> Option<&Reading> {
            self.app.strip().items().find_map(|item| match item {
                Pane::Terminal { id, control, .. } if *id == self.terminals[index] => {
                    control.reading()
                }
                _ => None,
            })
        }

        /// The copy mode of the terminal `index`, if it is on.
        fn copy_mode(&self, index: usize) -> Option<&CopyMode> {
            match self.reading(index)? {
                Reading::CopyMode(copying) => Some(copying.mode()),
                Reading::Links(_) => None,
            }
        }

        fn click_at(&mut self, x: f64, y: f64) {
            self.press_at(x, y, Left);
            self.release(Left);
        }

        fn selected(&mut self) -> Option<PaneId> {
            let dashboard = self.app.panes_mut().1;
            Some(dashboard.rows()[dashboard.selected()?].key)
        }

        fn focused(&self) -> usize {
            self.app.strip().focused_index()
        }
    }

    #[test]
    fn a_press_focuses_the_column_it_is_on() {
        for (x, index) in [(DASHBOARD, 0), (FIRST, 1), (SECOND, 2), (PAGE, 3)] {
            for button in [Left, Right] {
                let mut rig = rig();
                rig.click_at(FIRST, 50.0);
                rig.press_at(x, 50.0, button);
                assert_eq!(rig.focused(), index, "{x} {button:?}");
            }
        }
    }

    #[test]
    fn a_click_on_a_row_of_the_dashboard_selects_it_and_a_double_click_focuses_its_column() {
        let mut rig = rig();
        rig.click_at(DASHBOARD, 50.0);
        assert_eq!(rig.focused(), 0);
        assert_eq!(rig.selected(), Some(rig.terminals[1]));
        rig.click_at(DASHBOARD, 50.0);
        assert_eq!(rig.focused(), 2);
    }

    /// Brings up the terminal over the columns and paints it over the upper half of them, and returns its name.
    fn drop_down(rig: &mut Rig) -> PaneId {
        rig.key("t", ALT);
        let pane = *rig.log.borrow().opened.last().unwrap();
        let shows = Shows::Terminal {
            pane,
            grid: grid(2.0),
        };
        let column = rect(0.0, 0.0, 400.0, 50.0);
        rig.pointer.areas.insert(0, Area { column, shows });
        pane
    }

    #[test]
    fn a_click_on_the_terminal_over_the_columns_leaves_it_there() {
        let mut rig = rig();
        drop_down(&mut rig);
        rig.click_at(SECOND, 30.0);
        assert!(rig.app.drop_down().is_some());
        assert_eq!(rig.focused(), 3);
    }

    #[test]
    fn a_click_on_a_column_puts_the_terminal_over_it_away() {
        let mut rig = rig();
        drop_down(&mut rig);
        rig.click_at(SECOND, 80.0);
        assert!(rig.app.drop_down().is_none());
        assert_eq!(rig.focused(), 2);
    }

    #[test]
    fn a_file_is_dropped_into_the_terminal_over_the_columns() {
        let mut rig = rig();
        let pane = drop_down(&mut rig);
        assert!(rig.app.drop_file("/tmp/a"));
        let log = rig.log.borrow();
        assert_eq!(
            log.calls.last(),
            Some(&(pane, Call::Paste("/tmp/a ".to_owned())))
        );
    }

    #[test]
    fn a_click_on_the_dashboard_is_a_visit_to_go_back_from() {
        let mut rig = rig();
        rig.click_at(FIRST, 50.0);
        rig.click_at(DASHBOARD, 90.0);
        rig.key("a", ALT);
        assert_eq!(rig.focused(), 1);
    }

    #[test]
    fn two_clicks_on_different_rows_are_no_double_click() {
        let mut rig = rig();
        rig.click_at(DASHBOARD, 50.0);
        rig.click_at(DASHBOARD, 30.0);
        assert_eq!(rig.focused(), 0);
        assert_eq!(rig.selected(), Some(rig.terminals[0]));
    }

    #[test]
    fn another_button_or_a_click_off_the_rows_selects_nothing() {
        let mut rig = rig();
        rig.click_at(DASHBOARD, 50.0);
        rig.press_at(DASHBOARD, 30.0, Right);
        rig.click_at(DASHBOARD, 90.0);
        assert_eq!(rig.selected(), Some(rig.terminals[1]));
    }

    #[test]
    fn a_click_on_the_dashboard_goes_by_the_rows_painted_last() {
        let mut rig = rig();
        let [first, second] = rig.terminals;
        rig.app.focus_pane(first);
        let end = SessionEnd::Exited { failed: false };
        rig.app.handle(AppEvent::SessionEnded { pane: first, end });
        rig.app.list_columns_on_the_dashboard();
        rig.click_at(DASHBOARD, 50.0);
        assert_eq!(rig.selected(), Some(second));
        rig.click_at(DASHBOARD, 30.0);
        rig.click_at(DASHBOARD, 30.0);
        assert_eq!(rig.focused(), 0);
    }

    #[test]
    fn the_wheel_scrolls_the_terminal_under_the_pointer_and_leaves_the_focus() {
        let mut rig = rig();
        let [first, _] = rig.terminals;
        assert_eq!(rig.wheel_at(FIRST, Turn::Notches(1.0)), Outcome::Strip);
        assert_eq!(rig.wheel_at(FIRST, Turn::Pixels(-30.0)), Outcome::Strip);
        assert_eq!(rig.wheel_at(FIRST, Turn::Pixels(-5.0)), Outcome::Nothing);
        let scrolled = [Call::ScrollLines(3), Call::ScrollLines(-1)];
        assert_eq!(rig.log.borrow().calls, scrolled.map(|call| (first, call)));
        assert_eq!(rig.focused(), 3);
    }

    #[test]
    fn each_terminal_keeps_what_a_slow_swipe_left_over_on_it() {
        let mut rig = rig();
        for x in [FIRST, SECOND, SECOND, FIRST] {
            rig.wheel_at(x, Turn::Pixels(12.0));
        }
        let scrolled = rig.log.borrow().calls.clone();
        let [first, second] = rig.terminals;
        let line = Call::ScrollLines(1);
        assert_eq!(scrolled, [(second, line.clone()), (first, line)]);
    }

    /// Has the terminal `index` go into copy mode by the key, on the rows "6" to "9" of a history of ten.
    fn copy_mode_on(rig: &mut Rig, index: usize) {
        let numbers: Vec<String> = (0..10).map(|row| row.to_string()).collect();
        let rows: Vec<_> = numbers.iter().map(|row| hard(row)).collect();
        rig.log.borrow_mut().screen = screen(9, &rows[6..]);
        rig.log.borrow_mut().history = Some(History {
            text: screen(9, &rows),
            below: 0,
        });
        let pane = rig.terminals[index];
        rig.app.focus_pane(pane);
        rig.key("q", ALT);
        rig.app.handle(AppEvent::HistoryRead { pane });
    }

    #[test]
    fn in_copy_mode_the_wheel_moves_its_view_and_not_the_terminal() {
        let mut rig = rig();
        copy_mode_on(&mut rig, 0);
        assert_eq!(rig.wheel_at(FIRST, Turn::Notches(1.0)), Outcome::Strip);
        assert_eq!(rig.copy_mode(0).map(CopyMode::top), Some(3));
        assert!(rig.log.borrow().calls.is_empty());
    }

    #[test]
    fn a_program_on_the_alternate_screen_gets_a_key_for_every_notch_and_every_cell_swiped() {
        let mut rig = rig();
        rig.log.borrow_mut().modes.alternate_screen = true;
        rig.wheel_at(FIRST, Turn::Notches(2.0));
        rig.wheel_at(FIRST, Turn::Pixels(-25.0));
        rig.modifiers = SHIFT;
        rig.wheel_at(FIRST, Turn::Notches(1.0));
        rig.wheel_at(FIRST, Turn::Notches(-1.0));
        assert_eq!(
            rig.calls(),
            [
                Call::PagerKey(PagerKey::LineUp, 2),
                Call::PagerKey(PagerKey::LineDown, 1),
                Call::PagerKey(PagerKey::PageUp, 1),
                Call::PagerKey(PagerKey::PageDown, 1),
            ]
        );
    }

    #[test]
    fn a_program_that_asked_for_the_mouse_hears_of_every_notch_where_the_pointer_is() {
        let mut rig = rig_of_mouse_programs();
        rig.move_to(FIRST, 50.0);
        for alternate_screen in [false, true] {
            rig.log.borrow_mut().calls.clear();
            rig.log.borrow_mut().modes = Modes {
                alternate_screen,
                mouse: true,
            };
            rig.modifiers = ALT;
            rig.wheel_at(FIRST, Turn::Notches(2.0));
            rig.wheel_at(FIRST, Turn::Notches(-1.0));
            let report = |action| {
                Call::Mouse(MouseReport {
                    action,
                    modifiers: ALT,
                    cell: at(2, 4),
                    pixel: point(48.0, 48.0),
                })
            };
            let up = report(MouseAction::WheelUp);
            let down = report(MouseAction::WheelDown);
            assert_eq!(rig.calls(), [up.clone(), up, down]);
        }
    }

    #[test]
    fn shift_keeps_the_wheel_with_the_history_as_long_as_there_is_one() {
        let mut rig = rig();
        rig.log.borrow_mut().modes.mouse = true;
        rig.modifiers = SHIFT;
        rig.wheel_at(FIRST, Turn::Notches(1.0));
        assert_eq!(rig.calls(), [Call::ScrollLines(3)]);
        rig.log.borrow_mut().modes.alternate_screen = true;
        rig.wheel_at(FIRST, Turn::Notches(1.0));
        assert!(matches!(rig.calls()[1], Call::Mouse(_)));
    }

    #[test]
    fn copy_mode_keeps_the_wheel_from_a_program_that_asked_for_it() {
        let mut rig = rig();
        copy_mode_on(&mut rig, 0);
        rig.log.borrow_mut().modes = Modes {
            alternate_screen: true,
            mouse: true,
        };
        rig.wheel_at(FIRST, Turn::Notches(1.0));
        assert_eq!(rig.copy_mode(0).map(CopyMode::top), Some(3));
        assert_eq!(rig.calls(), []);
    }

    #[test]
    fn labels_over_links_go_away_when_the_wheel_scrolls_the_links_from_under_them() {
        let mut rig = rig();
        rig.log.borrow_mut().screen = screen(20, &[hard("http://a.example/")]);
        rig.app.focus_pane(rig.terminals[0]);
        rig.key("o", ALT);
        assert_eq!(rig.wheel_at(FIRST, Turn::Pixels(1.0)), Outcome::Nothing);
        assert!(rig.reading(0).is_some());
        assert_eq!(rig.wheel_at(FIRST, Turn::Notches(1.0)), Outcome::Strip);
        assert!(rig.reading(0).is_none());
        assert_eq!(rig.log.borrow().calls.len(), 1);
    }

    /// Has the first terminal lose its session.
    fn lose_first(rig: &mut Rig) {
        let end = SessionEnd::Lost(Lost {
            reason: "why".to_owned(),
            may_go_on: false,
        });
        let pane = rig.terminals[0];
        rig.app.handle(AppEvent::SessionEnded { pane, end });
    }

    #[test]
    fn a_terminal_that_lost_its_session_scrolls_like_any_other() {
        let mut rig = rig();
        lose_first(&mut rig);
        let turn = Turn::Notches(1.0);
        assert_eq!(rig.wheel_at(FIRST, turn), Outcome::Strip);
        assert_eq!(rig.log.borrow().calls.len(), 1);
        copy_mode_on(&mut rig, 0);
        assert_eq!(rig.wheel_at(FIRST, turn), Outcome::Strip);
        assert_eq!(rig.log.borrow().calls.len(), 1);
    }

    /// The strip with programs that asked for the mouse in its terminals.
    fn rig_of_mouse_programs() -> Rig {
        let rig = rig();
        rig.log.borrow_mut().modes.mouse = true;
        rig
    }

    /// What the mouse did over the cells of the terminals, with the row and the column.
    fn reported(rig: &Rig) -> Vec<(PaneId, MouseAction, (usize, usize))> {
        let calls = &rig.log.borrow().calls;
        calls
            .iter()
            .filter_map(|(pane, call)| match call {
                Call::Mouse(report) => {
                    Some((*pane, report.action, (report.cell.row, report.cell.col)))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_program_that_asked_for_the_mouse_hears_of_a_click_that_also_focuses_it() {
        let mut rig = rig_of_mouse_programs();
        let first = rig.terminals[0];
        assert_eq!(rig.press_at(FIRST, 50.0, Left), Outcome::Strip);
        rig.release(Left);
        assert_eq!(rig.focused(), 1);
        assert_eq!(
            reported(&rig),
            [
                (first, MouseAction::Move { held: None }, (2, 4)),
                (first, MouseAction::Press(Left), (2, 4)),
                (first, MouseAction::Release(Left), (2, 4)),
            ]
        );
    }

    #[test]
    fn the_pointer_selects_while_the_terminal_of_a_mouse_program_is_scrolled_back() {
        let mut rig = rig_of_text();
        rig.log.borrow_mut().modes.mouse = true;
        rig.log.borrow_mut().scrolled_back = true;
        rig.click_at(151.0, 10.0);
        rig.click_at(151.0, 10.0);
        assert_eq!(selected_text(&rig).as_deref(), Some("two"));
        assert_eq!(reported(&rig), []);
    }

    #[test]
    fn the_wheel_scrolls_the_terminal_of_a_mouse_program_down_to_the_bottom_first() {
        let mut rig = rig_of_mouse_programs();
        rig.log.borrow_mut().scrolled_back = true;
        rig.wheel_at(FIRST, Turn::Notches(-1.0));
        assert_eq!(rig.calls(), [Call::ScrollLines(-3)]);
        rig.log.borrow_mut().scrolled_back = false;
        rig.wheel_at(FIRST, Turn::Notches(-1.0));
        let first = rig.terminals[0];
        assert_eq!(
            reported(&rig).last(),
            Some(&(first, MouseAction::WheelDown, (2, 4)))
        );
    }

    #[test]
    fn a_program_still_hears_of_the_release_when_its_terminal_was_scrolled_back_meanwhile() {
        let mut rig = rig_of_mouse_programs();
        let first = rig.terminals[0];
        rig.press_at(FIRST, 50.0, Left);
        rig.log.borrow_mut().scrolled_back = true;
        rig.release(Left);
        assert_eq!(
            reported(&rig).last(),
            Some(&(first, MouseAction::Release(Left), (2, 4)))
        );
    }

    #[test]
    fn a_program_hears_of_a_move_once_for_every_cell() {
        let mut rig = rig_of_mouse_programs();
        let first = rig.terminals[0];
        for x in [103.0, 105.0, 113.0, 119.0] {
            rig.move_to(x, 5.0);
        }
        let moved = MouseAction::Move { held: None };
        assert_eq!(
            reported(&rig),
            [(first, moved, (0, 0)), (first, moved, (0, 1))]
        );
    }

    #[test]
    fn a_program_keeps_the_pointer_and_the_other_buttons_until_the_button_is_let_go() {
        let mut rig = rig_of_mouse_programs();
        let first = rig.terminals[0];
        rig.press_at(103.0, 5.0, Left);
        rig.log.borrow_mut().calls.clear();
        assert_eq!(rig.move_to(PAGE, 50.0), Outcome::Nothing);
        assert_eq!(rig.press(Right), Outcome::Nothing);
        rig.release(Left);
        rig.release(Right);
        assert_eq!(rig.focused(), 1);
        assert_eq!(
            reported(&rig),
            [
                (first, MouseAction::Move { held: Some(Left) }, (2, 8)),
                (first, MouseAction::Press(Right), (2, 8)),
                (first, MouseAction::Release(Left), (2, 8)),
                (first, MouseAction::Release(Right), (2, 8)),
            ]
        );
        assert!(matches!(rig.move_to(PAGE, 50.0), Outcome::Page(_)));
    }

    /// Paints the strip without the terminal or the page in `pane`, which is still open.
    fn paint_without(rig: &mut Rig, pane: PaneId) {
        rig.pointer.areas.retain(|area| match area.shows {
            Shows::Terminal { pane: shown, .. } | Shows::Page { pane: shown, .. } => shown != pane,
            Shows::Dashboard { .. } => true,
        });
        rig.pointer.forget_closed(|pane| rig.app.has_pane(pane));
    }

    #[test]
    fn a_program_hears_of_the_release_it_waits_for_once_its_column_is_out_of_view() {
        let mut rig = rig_of_mouse_programs();
        let first = rig.terminals[0];
        rig.press_at(FIRST, 50.0, Left);
        paint_without(&mut rig, first);
        rig.log.borrow_mut().calls.clear();
        rig.move_to(103.0, 5.0);
        assert_eq!(reported(&rig), []);
        rig.release(Left);
        assert_eq!(
            reported(&rig),
            [(first, MouseAction::Release(Left), (0, 0))]
        );
    }

    #[test]
    fn a_program_over_the_columns_hears_of_the_release_it_waits_for_once_it_is_put_away() {
        let mut rig = rig_of_mouse_programs();
        let pane = drop_down(&mut rig);
        rig.press_at(FIRST, 30.0, Left);
        rig.key("t", ALT);
        paint_without(&mut rig, pane);
        rig.log.borrow_mut().calls.clear();
        rig.release(Left);
        assert_eq!(reported(&rig), [(pane, MouseAction::Release(Left), (1, 8))]);
    }

    #[test]
    fn a_program_out_of_view_hears_of_no_release_whose_press_it_did_not_see() {
        let mut rig = rig_of_mouse_programs();
        let first = rig.terminals[0];
        rig.press_at(FIRST, 50.0, Left);
        paint_without(&mut rig, first);
        rig.log.borrow_mut().calls.clear();
        assert_eq!(rig.press(Right), Outcome::Nothing);
        rig.release(Right);
        assert_eq!(reported(&rig), []);
    }

    #[test]
    fn shift_keeps_presses_and_moves_from_the_program_except_the_release_it_waits_for() {
        let mut rig = rig_of_mouse_programs();
        rig.modifiers = SHIFT;
        rig.press_at(FIRST, 50.0, Left);
        rig.release(Left);
        assert_eq!(reported(&rig), []);
        rig.modifiers = Modifiers::default();
        rig.press(Left);
        rig.modifiers = SHIFT;
        rig.release(Left);
        assert_eq!(
            reported(&rig).last().map(|(_, action, _)| *action),
            Some(MouseAction::Release(Left))
        );
    }

    #[test]
    fn a_program_that_did_not_ask_or_is_covered_by_copy_mode_hears_nothing() {
        let mut rig = rig();
        rig.click_at(FIRST, 50.0);
        copy_mode_on(&mut rig, 0);
        rig.log.borrow_mut().modes.mouse = true;
        rig.click_at(FIRST, 50.0);
        assert_eq!(reported(&rig), []);
    }

    /// The strip with "one two" and "three" on the screen of its terminals.
    fn rig_of_text() -> Rig {
        let rig = rig();
        rig.log.borrow_mut().screen = screen(9, &[hard("one two"), hard("three")]);
        rig
    }

    /// The text selected in the copy mode of the first terminal, if that is on.
    fn selected_text(rig: &Rig) -> Option<String> {
        rig.copy_mode(0)?.selected_text()
    }

    /// The middle of the cell in column `col` of `row` of the first terminal.
    fn cell_of_first(row: u8, col: u8) -> (f64, f64) {
        let middle = |index, side| (f64::from(index) + 0.5) * side;
        (102.0 + middle(col, 10.0), 2.0 + middle(row, 20.0))
    }

    /// Moves the pointer on to the cell `to` of the first terminal.
    fn drag_on(rig: &mut Rig, to: (u8, u8)) -> Outcome {
        let (x, y) = cell_of_first(to.0, to.1);
        rig.move_to(x, y)
    }

    /// Presses the left button on the cell `from` of the first terminal and moves it to the cell `to`.
    fn drag(rig: &mut Rig, from: (u8, u8), to: (u8, u8)) -> Outcome {
        let (x, y) = cell_of_first(from.0, from.1);
        rig.press_at(x, y, Left);
        drag_on(rig, to)
    }

    #[test]
    fn dragging_over_a_terminal_selects_text_that_stays_for_the_keys_of_copy_mode() {
        let mut rig = rig_of_text();
        assert_eq!(drag(&mut rig, (0, 4), (1, 1)), Outcome::Strip);
        rig.release(Left);
        assert_eq!(rig.focused(), 1);
        assert_eq!(selected_text(&rig).as_deref(), Some("two\nth"));
        rig.move_to(FIRST, 10.0);
        rig.key("l", Modifiers::default());
        assert_eq!(selected_text(&rig).as_deref(), Some("two\nthr"));
    }

    #[test]
    fn a_click_alone_selects_nothing_and_leaves_the_terminal_running() {
        let mut rig = rig_of_text();
        rig.press_at(FIRST, 10.0, Left);
        assert_eq!(rig.move_to(FIRST + 1.0, 11.0), Outcome::Nothing);
        rig.release(Left);
        assert!(rig.copy_mode(0).is_none());
    }

    #[test]
    fn a_click_that_trembles_over_the_edge_of_a_cell_is_no_drag() {
        for (from, to) in [((151.0, 10.0), (152.0, 10.0)), ((150.0, 4.0), (150.0, 0.0))] {
            let mut rig = rig_of_text();
            rig.press_at(from.0, from.1, Left);
            rig.move_to(to.0, to.1);
            rig.pointer.tick(&mut rig.app, rig.now);
            rig.release(Left);
            assert!(rig.copy_mode(0).is_none(), "{from:?}");
        }
    }

    #[test]
    fn a_drag_starts_at_the_cell_pressed_on_and_follows_the_pointer_back_to_it() {
        let mut rig = rig_of_text();
        rig.press_at(151.0, 10.0, Left);
        rig.move_to(156.0, 10.0);
        assert_eq!(selected_text(&rig).as_deref(), Some("tw"));
        rig.move_to(151.0, 10.0);
        assert_eq!(selected_text(&rig).as_deref(), Some("t"));
    }

    #[test]
    fn a_click_leaves_the_copy_mode_a_drag_started_and_keeps_the_one_a_key_started() {
        let mut rig = rig_of_text();
        drag(&mut rig, (0, 0), (0, 2));
        rig.release(Left);
        rig.click_at(FIRST, 10.0);
        assert!(rig.copy_mode(0).is_none());
        rig.key("q", ALT);
        drag(&mut rig, (0, 0), (0, 2));
        rig.release(Left);
        rig.click_at(FIRST, 10.0);
        assert_eq!(selected_text(&rig).as_deref(), Some("one"));
    }

    #[test]
    fn a_double_click_selects_a_word_a_triple_click_a_row_and_the_next_one_nothing() {
        let mut rig = rig_of_text();
        let (x, y) = cell_of_first(0, 5);
        for selected in [None, Some("two"), Some("one two"), None] {
            rig.click_at(x, y);
            assert_eq!(selected_text(&rig).as_deref(), selected);
        }
    }

    #[test]
    fn the_pointer_trembling_in_a_double_click_keeps_the_word() {
        let mut rig = rig_of_text();
        let (x, y) = cell_of_first(0, 5);
        rig.click_at(x, y);
        rig.press_at(x, y, Left);
        rig.move_to(x + 10.0, y + 20.0);
        rig.release(Left);
        assert_eq!(selected_text(&rig).as_deref(), Some("two"));
    }

    #[test]
    fn a_double_click_may_tremble_over_the_edge_of_a_cell_between_its_presses() {
        let mut rig = rig_of_text();
        rig.press_at(151.0, 10.0, Left);
        rig.move_to(152.0, 10.0);
        rig.release(Left);
        rig.click_at(153.0, 11.0);
        assert_eq!(selected_text(&rig).as_deref(), Some("two"));
        rig.click_at(170.0, 10.0);
        assert_eq!(selected_text(&rig), None);
    }

    #[test]
    fn a_double_click_may_slip_by_up_to_half_the_height_of_a_cell() {
        for ((x, y), selected) in [
            ((151.0, 13.0), Some("two")),
            ((158.0, 4.0), Some("two")),
            ((151.0, 15.0), None),
        ] {
            let mut rig = rig_of_text();
            rig.click_at(151.0, 4.0);
            rig.click_at(x, y);
            assert_eq!(selected_text(&rig).as_deref(), selected, "{x} {y}");
        }
    }

    #[test]
    fn a_double_and_a_triple_click_that_slip_onto_the_next_row_stay_on_the_first() {
        let mut rig = rig_of_text();
        rig.click_at(151.0, 21.0);
        for selected in ["two", "one two"] {
            rig.click_at(151.0, 23.0);
            assert_eq!(selected_text(&rig).as_deref(), Some(selected));
        }
    }

    #[test]
    fn a_program_hears_where_the_second_click_of_two_is() {
        let mut rig = rig_of_mouse_programs();
        rig.press_at(FIRST, 21.0, Left);
        rig.release(Left);
        rig.press_at(FIRST, 23.0, Left);
        let presses: Vec<_> = reported(&rig)
            .into_iter()
            .filter(|(_, action, _)| *action == MouseAction::Press(Left))
            .map(|(_, _, cell)| cell)
            .collect();
        assert_eq!(presses, [(0, 4), (1, 4)]);
    }

    #[test]
    fn clicks_on_two_rows_of_the_dashboard_are_no_double_click_however_near_they_are() {
        let mut rig = rig();
        rig.click_at(DASHBOARD, 42.0);
        rig.click_at(DASHBOARD, 38.0);
        assert_eq!(rig.focused(), 0);
        assert_eq!(rig.selected(), Some(rig.terminals[0]));
    }

    #[test]
    fn a_double_click_on_a_row_of_the_dashboard_may_be_anywhere_on_the_row() {
        let mut rig = rig();
        rig.click_at(5.0, 41.0);
        rig.click_at(95.0, 59.0);
        assert_eq!(rig.focused(), 2);

        let mut rig = self::rig();
        rig.click_at(5.0, 41.0);
        scroll_strip(&mut rig, 5.0);
        rig.click_at(90.0, 59.0);
        assert_eq!(rig.focused(), 2);
    }

    /// Paints the strip `by` pixels further left, as after it was scrolled.
    fn scroll_strip(rig: &mut Rig, by: f64) {
        let moved = |rect: Rect| Rect {
            left: rect.left - by,
            ..rect
        };
        for area in &mut rig.pointer.areas {
            area.column = moved(area.column);
            match &mut area.shows {
                Shows::Terminal { grid, .. } => grid.origin.x -= by,
                Shows::Dashboard { rows } => {
                    for (_, row) in rows {
                        *row = moved(*row);
                    }
                }
                Shows::Page { page, .. } => *page = moved(*page),
            }
        }
    }

    #[test]
    fn a_double_and_a_triple_click_stay_on_their_cell_when_the_strip_scrolls_in_between() {
        for by in [30.0, 100.0, -100.0] {
            let mut rig = rig_of_text();
            let (x, y) = cell_of_first(0, 5);
            rig.click_at(x, y);
            for selected in ["two", "one two"] {
                scroll_strip(&mut rig, by);
                rig.click_at(x, y);
                assert_eq!(rig.focused(), 1, "{by}");
                assert_eq!(selected_text(&rig).as_deref(), Some(selected), "{by}");
            }
        }
    }

    #[test]
    fn a_program_hears_of_a_double_click_on_one_cell_though_the_strip_scrolls_in_between() {
        let mut rig = rig_of_mouse_programs();
        rig.press_at(FIRST, 50.0, Left);
        rig.release(Left);
        scroll_strip(&mut rig, 40.0);
        rig.press(Left);
        rig.release(Left);
        let cells: Vec<_> = reported(&rig).iter().map(|&(_, _, cell)| cell).collect();
        assert_eq!(cells, [(2, 4); 5]);
    }

    #[test]
    fn a_double_click_on_a_row_of_the_dashboard_stays_on_it_when_the_strip_scrolls_in_between() {
        let mut rig = rig();
        rig.click_at(DASHBOARD, 50.0);
        scroll_strip(&mut rig, 100.0);
        rig.click_at(DASHBOARD, 50.0);
        assert_eq!(rig.focused(), 2);
    }

    #[test]
    fn a_click_goes_on_from_none_on_a_terminal_that_is_out_of_view_by_now() {
        let mut rig = rig_of_text();
        let first = rig.terminals[0];
        rig.click_at(FIRST, 10.0);
        paint_without(&mut rig, first);
        scroll_strip(&mut rig, 100.0);
        rig.click_at(FIRST, 10.0);
        assert_eq!(rig.focused(), 2);
        assert!(rig.copy_mode(1).is_none());
    }

    #[test]
    fn a_click_goes_on_from_none_on_a_row_of_the_dashboard_that_is_gone_by_now() {
        let mut rig = rig();
        let first = rig.terminals[0];
        rig.click_at(DASHBOARD, 50.0);
        for area in &mut rig.pointer.areas {
            if let Shows::Dashboard { rows } = &mut area.shows {
                *rows = vec![(first, rect(0.0, 40.0, 100.0, 20.0))];
            }
        }
        rig.click_at(DASHBOARD, 50.0);
        assert_eq!(rig.selected(), Some(first));
        assert_eq!(rig.focused(), 0);
        rig.click_at(DASHBOARD, 50.0);
        assert_eq!(rig.focused(), 1);
    }

    #[test]
    fn a_press_right_after_a_drag_from_the_same_cell_is_no_double_click() {
        let mut rig = rig_of_text();
        drag(&mut rig, (0, 5), (0, 6));
        rig.release(Left);
        let (x, y) = cell_of_first(0, 5);
        rig.click_at(x, y);
        assert_eq!(selected_text(&rig), None);
    }

    #[test]
    fn a_selection_held_beyond_an_edge_scrolls_on_at_intervals_until_it_comes_back() {
        let mut rig = rig();
        copy_mode_on(&mut rig, 0);
        drag(&mut rig, (3, 0), (2, 0));
        let start = rig.now;
        assert_eq!(rig.pointer.tick(&mut rig.app, start), Outcome::Nothing);
        assert_eq!(rig.pointer.until(), None);
        rig.move_to(105.0, 1.0);
        for (waited, top) in [(0, 5), (49, 5), (50, 4), (100, 3)] {
            let now = start + Duration::from_millis(waited);
            rig.pointer.tick(&mut rig.app, now);
            assert_eq!(rig.copy_mode(0).map(CopyMode::top), Some(top), "{waited}");
        }
        let next = start + Duration::from_millis(150);
        assert_eq!(rig.pointer.until(), Some(next));
        assert_eq!(selected_text(&rig).as_deref(), Some("3\n4\n5\n6\n7\n8\n9"));
        rig.move_to(FIRST, 10.0);
        rig.pointer.tick(&mut rig.app, next);
        assert_eq!(rig.pointer.until(), None);
        assert_eq!(rig.copy_mode(0).map(CopyMode::top), Some(3));
    }

    #[test]
    fn a_press_pulled_straight_over_the_edge_selects_from_the_cell_it_was_on() {
        let mut rig = rig();
        copy_mode_on(&mut rig, 0);
        rig.press_at(105.0, 5.0, Left);
        rig.move_to(105.0, -1.0);
        let outcome = rig.pointer.tick(&mut rig.app, rig.now);
        assert_eq!(outcome, Outcome::Strip);
        assert_eq!(selected_text(&rig).as_deref(), Some("5\n6"));
    }

    #[test]
    fn the_further_beyond_the_edge_a_selection_is_held_the_faster_it_scrolls() {
        let mut rig = rig();
        copy_mode_on(&mut rig, 0);
        drag(&mut rig, (3, 0), (2, 0));
        rig.move_to(FIRST, -50.0);
        rig.pointer.tick(&mut rig.app, rig.now);
        assert_eq!(rig.copy_mode(0).map(CopyMode::top), Some(3));
        rig.move_to(FIRST, 105.0);
        rig.now += SCROLL_INTERVAL;
        rig.pointer.tick(&mut rig.app, rig.now);
        assert_eq!(rig.copy_mode(0).map(CopyMode::top), Some(5));
    }

    #[test]
    fn a_press_below_the_last_row_scrolls_nothing_before_it_is_dragged() {
        let mut rig = rig_of_text();
        rig.press_at(FIRST, 95.0, Left);
        assert_eq!(rig.pointer.tick(&mut rig.app, rig.now), Outcome::Nothing);
        rig.release(Left);
        rig.pointer.tick(&mut rig.app, rig.now);
        assert!(rig.copy_mode(0).is_none());
        assert_eq!(rig.pointer.until(), None);
    }

    #[test]
    fn dragging_with_the_right_button_selects_nothing() {
        let mut rig = rig_of_text();
        rig.press_at(FIRST, 10.0, Right);
        rig.move_to(FIRST + 20.0, 10.0);
        assert!(rig.copy_mode(0).is_none());
    }

    #[test]
    fn shift_selects_over_a_program_that_asked_for_the_mouse() {
        let mut rig = rig_of_text();
        rig.log.borrow_mut().modes.mouse = true;
        rig.modifiers = SHIFT;
        drag(&mut rig, (0, 0), (0, 2));
        rig.modifiers = Modifiers::default();
        drag_on(&mut rig, (0, 6));
        assert_eq!(selected_text(&rig).as_deref(), Some("one two"));
        assert_eq!(reported(&rig), []);
    }

    #[test]
    fn a_drag_keeps_its_terminal_when_the_pointer_leaves_the_column() {
        let mut rig = rig_of_text();
        drag(&mut rig, (0, 4), (0, 5));
        assert_eq!(rig.move_to(PAGE, 10.0), Outcome::Strip);
        assert_eq!(rig.press(Right), Outcome::Nothing);
        rig.release(Right);
        rig.release(Left);
        assert_eq!(selected_text(&rig).as_deref(), Some("two"));
        assert!(matches!(rig.move_to(PAGE, 10.0), Outcome::Page(_)));
    }

    #[test]
    fn a_drag_goes_on_selecting_nothing_once_copy_mode_was_left() {
        let mut rig = rig_of_text();
        drag(&mut rig, (0, 0), (0, 2));
        rig.key("q", Modifiers::default());
        assert!(rig.copy_mode(0).is_none());
        assert_eq!(drag_on(&mut rig, (1, 2)), Outcome::Nothing);
        rig.release(Left);
        assert!(rig.copy_mode(0).is_none());
    }

    #[test]
    fn dragging_over_labels_puts_copy_mode_in_their_place() {
        let mut rig = rig();
        rig.log.borrow_mut().screen = screen(20, &[hard("http://a.example/")]);
        rig.app.focus_pane(rig.terminals[0]);
        rig.key("o", ALT);
        drag(&mut rig, (0, 0), (0, 3));
        assert_eq!(selected_text(&rig).as_deref(), Some("http"));
    }

    #[test]
    fn files_dropped_together_are_typed_into_the_focused_terminal_in_one_line() {
        let mut rig = rig();
        copy_mode_on(&mut rig, 0);
        assert!(rig.app.drop_file("/tmp/a b"));
        assert!(rig.app.drop_file("/tmp/c"));
        assert!(rig.copy_mode(0).is_none());
        let bottom = Call::Scroll(Scroll::Bottom);
        let typed = [
            bottom.clone(),
            Call::Paste("'/tmp/a b' ".to_owned()),
            bottom,
            Call::Paste("/tmp/c ".to_owned()),
        ];
        assert_eq!(rig.calls(), typed);
        let first = rig.terminals[0];
        assert!(
            rig.log
                .borrow()
                .calls
                .iter()
                .all(|(pane, _)| *pane == first)
        );
    }

    #[test]
    fn a_file_dropped_without_a_terminal_to_take_it_goes_nowhere() {
        for path in ["/tmp/a", "/tmp/a\nb"] {
            let mut rig = rig();
            assert!(!rig.app.drop_file(path));
            lose_first(&mut rig);
            rig.app.focus_pane(rig.terminals[0]);
            assert!(!rig.app.drop_file(path));
            assert_eq!(rig.calls(), []);
            assert_eq!(told(&mut rig), None);
        }
    }

    /// What the user is told over the window.
    fn told(rig: &mut Rig) -> Option<String> {
        rig.app.notice_mut().keep_up(rig.now);
        rig.app.notice().text().map(str::to_owned)
    }

    #[test]
    fn a_file_whose_name_could_press_keys_is_not_typed_and_the_user_told() {
        for path in ["/tmp/a\u{15}b\r", "/tmp/a\nb", "/tmp/\u{1b}[201~b"] {
            let mut rig = rig();
            rig.app.focus_pane(rig.terminals[0]);
            assert!(!rig.app.drop_file(path), "{path:?}");
            assert_eq!(rig.calls(), []);
            assert_eq!(
                told(&mut rig).as_deref(),
                Some("the path of a dropped file holds control characters, so it was not typed")
            );
        }
    }

    #[test]
    fn a_page_hears_of_the_wheel_and_the_dashboard_does_not() {
        let mut rig = rig();
        let on_page = OnPage {
            pane: rig.page,
            at: point(48.0, 48.0),
        };
        let turn = Turn::Notches(1.0);
        assert_eq!(rig.wheel_at(PAGE, turn), Outcome::Page(on_page));
        assert_eq!(rig.wheel_at(DASHBOARD, turn), Outcome::Nothing);
    }

    #[test]
    fn a_press_beside_the_columns_leaves_the_focus() {
        let mut rig = rig();
        rig.click_at(FIRST, 50.0);
        rig.press_at(FIRST, 150.0, Left);
        assert_eq!(rig.focused(), 1);
    }

    #[test]
    fn a_press_on_the_frame_of_a_page_focuses_it_without_the_page_hearing_of_it() {
        let mut rig = rig();
        rig.click_at(FIRST, 50.0);
        assert_eq!(rig.press_at(301.0, 50.0, Left), Outcome::Strip);
        assert_eq!(rig.focused(), 3);
        assert_eq!(rig.release(Left), Outcome::Nothing);
    }

    #[test]
    fn a_page_keeps_the_pointer_and_the_other_buttons_until_the_button_is_let_go() {
        let mut rig = rig();
        rig.press_at(PAGE, 50.0, Left);
        assert!(rig.pointer.is_held());
        let on_edge = Outcome::Page(OnPage {
            pane: rig.page,
            at: point(0.0, 48.0),
        });
        assert_eq!(rig.move_to(FIRST, 50.0), on_edge);
        assert_eq!(rig.press(Right), on_edge);
        assert_eq!(rig.focused(), 3);
        assert_eq!(rig.release(Left), on_edge);
        assert_eq!(rig.release(Right), on_edge);
        assert!(!rig.pointer.is_held());
        assert_eq!(rig.move_to(FIRST, 50.0), Outcome::Nothing);
    }

    fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn rect(left: f64, top: f64, width: f64, height: f64) -> Rect {
        Rect {
            left,
            top,
            width,
            height,
        }
    }

    /// The page of `rig` alone in view, from 100, 0 to 500, 400, with a prompt over it or not.
    fn over_page(prompt: Option<Rect>) -> Rig {
        let mut rig = rig();
        let area = Area {
            column: rect(98.0, 0.0, 404.0, 400.0),
            shows: Shows::Page {
                pane: rig.page,
                page: rect(100.0, 0.0, 400.0, 400.0),
            },
        };
        rig.pointer.painted(vec![area], prompt);
        rig
    }

    fn prompt() -> Option<Rect> {
        Some(rect(140.0, 150.0, 320.0, 30.0))
    }

    #[test]
    fn a_page_hears_of_the_release_it_waits_for_once_its_column_is_out_of_view() {
        let mut rig = rig();
        let page = rig.page;
        rig.press_at(PAGE, 50.0, Left);
        paint_without(&mut rig, page);
        assert_eq!(rig.move_to(200.0, 60.0), Outcome::Nothing);
        let at = point(0.0, 58.0);
        assert_eq!(rig.release(Left), Outcome::Page(OnPage { pane: page, at }));
        assert!(!rig.pointer.is_held());
    }

    #[test]
    fn a_page_out_of_view_hears_of_no_release_whose_press_it_did_not_see() {
        let mut rig = rig();
        let page = rig.page;
        rig.press_at(PAGE, 50.0, Left);
        paint_without(&mut rig, page);
        assert_eq!(rig.press(Right), Outcome::Nothing);
        assert_eq!(rig.release(Right), Outcome::Nothing);
    }

    #[test]
    fn a_page_hears_where_on_it_the_pointer_is() {
        let mut rig = over_page(None);
        let on_page = OnPage {
            pane: rig.page,
            at: point(200.0, 160.0),
        };
        assert_eq!(rig.move_to(300.0, 160.0), Outcome::Page(on_page));
    }

    #[test]
    fn the_pointer_beside_the_prompt_reaches_the_page_and_on_the_prompt_does_not() {
        let mut rig = over_page(prompt());
        assert!(matches!(rig.move_to(300.0, 300.0), Outcome::Page(_)));
        assert_eq!(rig.move_to(300.0, 160.0), Outcome::Nothing);
    }

    #[test]
    fn a_press_on_the_prompt_over_a_terminal_selects_nothing() {
        let mut rig = rig();
        copy_mode_on(&mut rig, 0);
        rig.paint(Some(rect(102.0, 45.0, 96.0, 16.0)));
        assert_eq!(rig.press_at(105.0, 50.0, Left), Outcome::Nothing);
        rig.move_to(125.0, 50.0);
        assert_eq!(selected_text(&rig), None);
        assert_eq!(rig.wheel_at(FIRST, Turn::Notches(1.0)), Outcome::Nothing);
    }

    #[test]
    fn the_pointer_off_every_page_reaches_none() {
        let mut rig = over_page(None);
        assert_eq!(rig.move_to(50.0, 160.0), Outcome::Nothing);
    }

    #[test]
    fn a_page_out_of_view_takes_no_pointer() {
        let mut rig = over_page(None);
        rig.pointer.painted(Vec::new(), None);
        assert_eq!(rig.move_to(300.0, 160.0), Outcome::Nothing);
    }

    #[test]
    fn a_point_on_the_page_stays_where_it_is() {
        let page = rect(100.0, 50.0, 400.0, 300.0);
        assert_eq!(
            nearest_on_page(page, point(220.5, 130.0)),
            point(120.5, 80.0)
        );
    }

    #[test]
    fn a_point_left_of_or_above_the_page_moves_to_its_near_edges() {
        let page = rect(100.0, 50.0, 400.0, 300.0);
        assert_eq!(nearest_on_page(page, point(70.0, 45.0)), point(0.0, 0.0));
    }

    #[test]
    fn a_point_right_of_or_below_the_page_moves_a_pixel_inside_its_far_edges() {
        let page = rect(100.0, 50.0, 400.0, 300.0);
        assert_eq!(
            nearest_on_page(page, point(500.0, 1000.0)),
            point(399.0, 299.0)
        );
    }

    #[test]
    fn a_page_without_area_keeps_the_point_at_its_corner() {
        let page = rect(0.0, 0.0, 0.0, 0.0);
        assert_eq!(nearest_on_page(page, point(10.0, -10.0)), point(0.0, 0.0));
    }
}
