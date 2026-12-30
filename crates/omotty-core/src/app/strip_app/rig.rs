//! An app for the tests of the strip, on terminals that record what they are asked for.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use crate::app::fake_clipboard::{ClipboardLog, FakeClipboard};
use crate::app::fake_default_browser::FakeDefaultBrowser;
use crate::app::fake_editor::FakeEditor;
use crate::app::fake_notifier::FakeNotifier;
use crate::app::fake_page::{FakePages, PageLog, PageState, rect};
use crate::app::fake_strip_store::left_behind;
use crate::app::page_control::Overlay;
use crate::app::pane::Pane;
use crate::app::strip_app::{Flow, StripApp};
use crate::app::workspace::RowContent;
use crate::domain::font_size::FontSize;
use crate::domain::key_input::{Key, KeyInput};
use crate::domain::key_stroke::{Code, KeyCode, KeyStroke};
use crate::domain::links::Link;
use crate::domain::mouse_report::MouseReport;
use crate::domain::pane_id::PaneId;
use crate::domain::program_status::{Record, State, StatusEvent};
use crate::domain::screen_text::ScreenText;
use crate::domain::screen_text::tests::{hard, screen};
use crate::domain::scroll::PromptJump;
use crate::domain::settings::Settings;
use crate::domain::strip_keys::{Chord, Modifiers};
use crate::domain::working_dir::{CwdChange, Locality};
use crate::port::column_request::{Answer, ColumnRequest, Reply, Wanted};
use crate::port::desktop::Desktop;
use crate::port::event::AppEvent;
use crate::port::notifier::Notification;
use crate::port::pages::{ClickablesRequest, Scroll, Url};
use crate::port::terminals::{
    Command, History, Lost, Modes, PagerKey, PasteTooLong, SessionEnd, Start, Terminal, Terminals,
};

/// What the fake terminals were asked to do, shared with the test that drives the app.
#[derive(Default)]
pub(super) struct Log {
    pub(super) opened: Vec<(PaneId, Start)>,
    /// One per opened terminal, set by the test once the daemon has answered for it.
    pub(super) sessions: Vec<Rc<Cell<Option<u128>>>>,
    /// One per opened terminal, in logical pixels.
    pub(super) font_sizes: Vec<Rc<Cell<f32>>>,
    pub(super) destroyed: Vec<u128>,
    /// The names the terminals had whose sessions are to end though nobody knows them yet.
    pub(super) destroyed_once_known: Vec<Rc<Cell<Option<u128>>>>,
    pub(super) keys: Vec<KeyInput>,
    pub(super) pasted: Vec<String>,
    pub(super) scrolled: Vec<Scroll>,
    pub(super) history: Option<History>,
    /// How many terminals went on with their last screen.
    pub(super) kept_screens: usize,
    /// The sessions whose history the terminals were to keep.
    pub(super) keeping: Vec<u128>,
    /// The sessions whose history the terminals went on with.
    pub(super) taken_up: Vec<u128>,
    pub(super) refuse_next_open: bool,
    /// What every terminal has on screen when its snapshot is taken.
    pub(super) screen: ScreenText,
}

pub(super) struct FakeTerminal {
    pub(super) session: Rc<Cell<Option<u128>>>,
    pub(super) font_size: Rc<Cell<f32>>,
    pub(super) log: Rc<RefCell<Log>>,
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

    fn scrolled_back(&self) -> bool {
        false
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

    fn keep_screen(&mut self) {
        self.log.borrow_mut().kept_screens += 1;
    }

    fn keep_history(&mut self) {
        self.log.borrow_mut().keeping.extend(self.session.get());
    }

    fn take_up_history(&mut self) {
        self.log.borrow_mut().taken_up.extend(self.session.get());
    }

    fn set_font_size(&mut self, font_size: FontSize) {
        self.font_size.set(font_size.logical_px());
    }
}

pub(super) struct FakeTerminals(pub(super) Rc<RefCell<Log>>);

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refused;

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

pub(super) fn here() -> Locality {
    Locality {
        home: Some(PathBuf::from("/home/me")),
        host: "box".to_owned(),
    }
}

pub(super) type App = StripApp<FakeTerminals, FakePages, FakeClipboard>;

pub(super) fn desktop() -> Desktop {
    Desktop {
        browser: Box::new(FakeDefaultBrowser::default()),
        notifier: Box::new(FakeNotifier::default()),
        editor: Box::new(FakeEditor::default()),
    }
}

pub(super) fn home() -> Url {
    Url::parse("https://example.test/").unwrap()
}

pub(super) fn settings() -> Settings {
    Settings {
        home: home(),
        font_size: FontSize::new(14.0),
        // So that closing a column ends what it showed at once, unless a test is about bringing it back.
        bring_back_within: Duration::ZERO,
        ..Settings::default()
    }
}

pub(super) fn app_with(parked: &[u128]) -> (App, Rc<RefCell<Log>>) {
    let (app, log, _) = app_with_pages(parked);
    (app, log)
}

pub(super) fn app_with_pages(parked: &[u128]) -> (App, Rc<RefCell<Log>>, Rc<RefCell<PageLog>>) {
    let (app, log, pages, _) = app_with_clipboard(parked);
    (app, log, pages)
}

pub(super) type Shared<T> = Rc<RefCell<T>>;

pub(super) fn app_with_clipboard(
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

pub(super) fn chord(modifiers: Modifiers, key: &str) -> Chord<'_> {
    Chord::new(modifiers, key)
}

pub(super) const ALT: Modifiers = Modifiers {
    control: false,
    alt: true,
    shift: false,
    platform: false,
    function: false,
};

pub(super) const ALT_SHIFT: Modifiers = Modifiers { shift: true, ..ALT };

pub(super) const CMD: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: true,
    function: false,
};

pub(super) const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..CMD };

pub(super) fn typed(text: &str) -> KeyInput {
    KeyInput {
        key: Key::Character(text.to_owned()),
        text: Some(text.to_owned()),
        modifiers: Modifiers::default(),
    }
}

/// The press of `input` on some physical key.
pub(super) fn stroke(input: KeyInput) -> KeyStroke {
    KeyStroke {
        input,
        code: KeyCode(1),
        position: Code::Unidentified,
        pressed: true,
        repeat: false,
    }
}

/// Presses `key` with `modifiers`, as a key that both names a chord and types its text.
pub(super) fn press(app: &mut App, modifiers: Modifiers, key: &str) -> Flow {
    let input = KeyInput {
        modifiers,
        ..typed(key)
    };
    app.key(Some(chord(modifiers, key)), &stroke(input))
        .unwrap_or_else(|_| panic!("no terminal is opened by {key}"))
}

/// Goes on holding `key` with `modifiers`, as [`press`] pressed it.
pub(super) fn hold(app: &mut App, modifiers: Modifiers, key: &str) {
    let input = KeyInput {
        modifiers,
        ..typed(key)
    };
    let held = held(&stroke(input));
    app.key(Some(chord(modifiers, key)), &held)
        .unwrap_or_else(|_| panic!("holding {key} opens nothing"));
}

/// `stroke` over again, as its key is held.
pub(super) fn held(stroke: &KeyStroke) -> KeyStroke {
    KeyStroke {
        repeat: true,
        ..stroke.clone()
    }
}

pub(super) fn focus_dashboard(app: &mut App) {
    while app.strip().focused_index() > 0 {
        press(app, ALT, "h");
    }
}

pub(super) fn create_in(directory: &str) -> Start {
    Start::Create {
        cwd: Some(PathBuf::from(directory)),
    }
}

/// The start of the terminal opened last.
pub(super) fn last_start(log: &RefCell<Log>) -> Option<Start> {
    starts(log).pop()
}

pub(super) fn report_cwd(app: &mut App, log: &RefCell<Log>, cwd: &str) {
    log.borrow().sessions[0].set(Some(4));
    app.handle(AppEvent::Cwd(CwdChange {
        session: 4,
        cwd: Some(cwd.to_owned()),
    }));
}

pub(super) fn starts(log: &RefCell<Log>) -> Vec<Start> {
    log.borrow()
        .opened
        .iter()
        .map(|(_, start)| start.clone())
        .collect()
}

pub(super) fn end_session(app: &mut App, pane: PaneId, end: SessionEnd) -> Flow {
    app.handle(AppEvent::SessionEnded { pane, end })
}

/// Tells that the terminal in `pane` is done reading what `session` showed.
pub(super) fn history_kept(
    app: &mut App,
    pane: PaneId,
    session: u128,
    read: Result<(), String>,
) -> Flow {
    app.handle(AppEvent::HistoryKept {
        pane,
        session,
        read,
    })
}

/// The same as [`app_running_a_command`], after the command ended.
pub(super) fn app_after_a_command() -> (App, Shared<Log>, PaneId) {
    let (mut app, log, pane) = app_running_a_command();
    end_session(&mut app, pane, SessionEnd::Exited { failed: false });
    (app, log, pane)
}

pub(super) fn lost(may_go_on: bool) -> SessionEnd {
    SessionEnd::Lost(Lost {
        reason: "why".to_owned(),
        may_go_on,
    })
}

pub(super) fn press_enter(app: &mut App) {
    press_named(app, &stroke(enter()));
}

pub(super) fn hold_enter(app: &mut App) {
    press_named(app, &held(&stroke(enter())));
}

pub(super) fn enter() -> KeyInput {
    KeyInput {
        key: Key::Enter,
        text: Some("\r".to_owned()),
        modifiers: Modifiers::default(),
    }
}

pub(super) fn press_escape(app: &mut App) {
    press_named(app, &stroke(escape()));
}

pub(super) fn hold_escape(app: &mut App) {
    press_named(app, &held(&stroke(escape())));
}

fn escape() -> KeyInput {
    KeyInput {
        key: Key::Escape,
        text: None,
        modifiers: Modifiers::default(),
    }
}

/// Hands `app` a press of a key that has a name.
fn press_named(app: &mut App, stroke: &KeyStroke) {
    let name = stroke.input.key.name();
    let chord = name.map(|name| Chord::new(stroke.input.modifiers, name));
    assert!(app.key(chord, stroke).is_ok());
}

/// An app whose focused terminal runs a command as session 5, with the name of its pane.
pub(super) fn app_running_a_command() -> (App, Shared<Log>, PaneId) {
    let (mut app, log) = app_with(&[4]);
    ask(&mut app, 4, Wanted::Terminal(run_make()));
    log.borrow().sessions[1].set(Some(5));
    press(&mut app, ALT, "l");
    let (pane, _) = log.borrow().opened[1];
    (app, log, pane)
}

/// Reports `state` for the session of the terminal opened first.
pub(super) fn report_status(app: &mut App, log: &RefCell<Log>, state: &str) {
    log.borrow().sessions[0].set(Some(4));
    app.handle(AppEvent::Status(StatusEvent::Changed {
        session: 4,
        records: vec![root_record(state)],
        at: Instant::now(),
    }));
}

pub(super) fn root_record(state: &str) -> Record {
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
pub(super) fn shown_state(app: &mut App) -> Option<State> {
    app.list_columns_on_the_dashboard();
    let RowContent::Terminal { status, .. } = &app.panes_mut().1.rows()[0].content;
    status.as_ref().map(|status| status.state)
}

/// An app holding the terminals of sessions 4 and 5, the latter focused, with the notifications it raises.
pub(super) fn app_that_calls() -> (App, Shared<Vec<Notification>>) {
    let (app, _, raised) = app_that_calls_with_its_log();
    (app, raised)
}

/// The same as [`app_that_calls`], with the log of its terminals.
pub(super) fn app_that_calls_with_its_log() -> (App, Shared<Log>, Shared<Vec<Notification>>) {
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
    (app, log, raised)
}

/// Has a program in `session` send `body` as a notification without a title.
pub(super) fn say(app: &mut App, session: u128, body: &str) {
    say_at(app, session, body, Instant::now());
}

/// The same as [`say`], with the daemon having told of it `at` some time.
pub(super) fn say_at(app: &mut App, session: u128, body: &str, at: Instant) {
    app.handle(AppEvent::ProgramNotified {
        session,
        title: None,
        body: body.to_owned(),
        at,
    });
}

pub(super) fn report(app: &mut App, session: u128, state: &str) {
    report_at(app, session, state, Instant::now());
}

/// The same as [`report`], with the daemon having told of it `at` some time.
pub(super) fn report_at(app: &mut App, session: u128, state: &str, at: Instant) {
    app.handle(AppEvent::Status(StatusEvent::Changed {
        session,
        records: vec![root_record(state)],
        at,
    }));
}

pub(super) fn open_page(app: &mut App) {
    assert_eq!(press(app, ALT, "b"), Flow::Continue);
}

pub(super) fn page_states(pages: &RefCell<PageLog>) -> Vec<Rc<PageState>> {
    pages.borrow().states.clone()
}

pub(super) const MINUTE: Duration = Duration::from_secs(60);

/// The sessions of the terminals in their columns, in strip order.
pub(super) fn shown_sessions(app: &App) -> Vec<Option<u128>> {
    let terminals = app
        .strip()
        .items()
        .filter(|pane| pane.terminal_id().is_some());
    terminals.map(Pane::session).collect()
}

/// What the user is told over the focused terminal.
pub(super) fn told(app: &App) -> Option<String> {
    match app.strip().focused() {
        Some(Pane::Terminal {
            control, origin, ..
        }) => origin.notice(control),
        _ => None,
    }
}

/// The panes in their columns, in strip order, without the dashboard.
pub(super) fn pane_ids(app: &App) -> Vec<PaneId> {
    app.strip().items().filter_map(Pane::id).collect()
}

pub(super) fn focused_hints_open(app: &App) -> bool {
    matches!(
        app.strip().focused(),
        Some(Pane::Page { control, .. }) if matches!(control.overlay(), Overlay::Hints { .. })
    )
}

/// The request for clickables the pages were sent last.
pub(super) fn latest_request(pages: &RefCell<PageLog>) -> ClickablesRequest {
    *pages
        .borrow()
        .clickables_requests
        .last()
        .expect("no request for clickables")
}

/// Presses `f` on the focused page and answers it with one clickable, so that hints are open.
pub(super) fn open_hints(app: &mut App, pages: &RefCell<PageLog>) {
    let (pane, _) = pages.borrow().opened[0].clone();
    press(app, Modifiers::default(), "f");
    app.handle(AppEvent::Clickables {
        pane,
        request: latest_request(pages),
        targets: vec![rect(0.0, 0.0)],
    });
    assert!(focused_hints_open(app));
}

/// An app holding the terminals of sessions 4 and 5, the latter focused.
pub(super) fn app_with_two_terminals() -> (App, Shared<Log>, Shared<PageLog>) {
    let (app, log, pages) = app_with_pages(&[4, 5]);
    for (opened, session) in log.borrow().sessions.iter().zip([4, 5]) {
        opened.set(Some(session));
    }
    (app, log, pages)
}

/// Has a program in the terminal of session `asker` ask for `wanted`, handing back what it is told at once.
pub(super) fn ask(app: &mut App, asker: u128, wanted: Wanted) -> Option<Answer> {
    let answered = ask_until(app, asker, wanted, Instant::now() + MINUTE);
    answered.try_recv().ok()
}

/// The same as [`ask`] for a program that waits until `until`, handing back where it hears the answer.
pub(super) fn ask_until(
    app: &mut App,
    asker: u128,
    wanted: Wanted,
    until: Instant,
) -> Receiver<Answer> {
    let (request, answered) = request(asker, wanted, until);
    app.handle(AppEvent::ColumnRequested(request));
    answered
}

/// What a program in the terminal showing `asker` that waits until `until` asks with, and where it hears the answer.
pub(super) fn request(
    asker: u128,
    wanted: Wanted,
    until: Instant,
) -> (ColumnRequest, Receiver<Answer>) {
    let (answer, answered) = std::sync::mpsc::channel();
    let request = ColumnRequest {
        asker,
        wanted,
        until,
        // Nobody listens any more in the tests that are about something else.
        reply: Reply::new(move |said| drop(answer.send(said))),
    };
    (request, answered)
}

pub(super) fn run_make() -> Start {
    Start::Run {
        cwd: PathBuf::from("/srv"),
        command: Command {
            program: "make".to_owned(),
            args: vec![],
        },
    }
}

/// Starts copy mode on the focused terminal, which shows `hello world` with its cursor at the start.
pub(super) fn enter_copy_mode(app: &mut App, log: &RefCell<Log>) {
    log.borrow_mut().screen = screen(12, &[hard("hello world")]);
    press(app, ALT, "q");
    assert_eq!(in_copy_mode(app), 1);
}

/// How many terminals are in copy mode.
pub(super) fn in_copy_mode(app: &App) -> usize {
    let on = |pane: &&Pane<_, _>| matches!(pane, Pane::Terminal { control, .. } if control.copy_mode().is_some());
    app.strip().items().filter(on).count()
}

pub(super) fn font_sizes(log: &RefCell<Log>) -> Vec<f32> {
    let log = log.borrow();
    log.font_sizes.iter().map(|size| size.get()).collect()
}

/// An app with the terminal over the columns in sight, and the log of its terminals, that one last.
pub(super) fn app_with_drop_down() -> (App, Shared<Log>) {
    let (mut app, log) = app_with(&[4]);
    log.borrow().sessions[0].set(Some(4));
    press(&mut app, ALT, "t");
    log.borrow().sessions[1].set(Some(7));
    (app, log)
}
