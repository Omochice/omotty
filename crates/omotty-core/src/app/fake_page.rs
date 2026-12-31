//! Pages that record what they are asked, for the tests that drive the app without an engine.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use crate::domain::geometry::{Point, Rect};
use crate::domain::key_stroke::KeyStroke;
use crate::domain::pane_id::PaneId;
use crate::port::pages::{ClickablesRequest, FieldRequest, Page, Pages, Scroll, Url};

/// One thing a fake page was asked to do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Call {
    Load(Url),
    Back,
    Forward,
    Reload,
    Scroll(Scroll),
    Key(KeyStroke),
    Click(Point),
    FindClickables,
    Find(String),
    NextMatch,
    PreviousMatch,
    LeaveEditing,
    ReadField(FieldRequest),
    WriteField {
        request: FieldRequest,
        text: String,
        focus: bool,
    },
}

/// What a fake page answers, set by the test as the engine would.
#[derive(Debug, Default)]
pub(crate) struct PageState {
    pub title: RefCell<Option<String>>,
    pub url: RefCell<Option<Url>>,
    pub editing: Cell<bool>,
    /// Whether its document is not there yet.
    pub waiting: Cell<bool>,
    /// How often it began to load.
    pub loads: Cell<u64>,
}

/// What the fake pages were asked to do, shared with the test that drives the app.
#[derive(Debug, Default)]
pub(crate) struct PageLog {
    pub calls: Vec<Call>,
    /// Every key a page was handed, with the page it went to, which `calls` does not tell apart.
    pub keys: Vec<(PaneId, KeyStroke)>,
    /// Every request for clickables a page was sent, in order, for the test to answer.
    pub clickables_requests: Vec<ClickablesRequest>,
    pub opened: Vec<(PaneId, Url)>,
    /// Every page opened because another asked for it, with the page that asked.
    pub opened_for: Vec<(PaneId, PaneId)>,
    /// One per opened page, in order, for the test to answer through.
    pub states: Vec<Rc<PageState>>,
    pub closed: Vec<PaneId>,
    /// `"page"` or `"pages"`, in the order they were dropped.
    pub dropped: Vec<&'static str>,
    pub refuse_next_open: bool,
}

pub(crate) struct FakePage {
    pane: PaneId,
    state: Rc<PageState>,
    log: Rc<RefCell<PageLog>>,
}

impl FakePage {
    /// A page named `pane` logging into `log`, with the state the test answers through.
    pub(crate) fn new(pane: PaneId, log: Rc<RefCell<PageLog>>) -> (Self, Rc<PageState>) {
        let state = Rc::new(PageState::default());
        let page = Self {
            pane,
            state: Rc::clone(&state),
            log,
        };
        (page, state)
    }

    fn record(&self, call: Call) {
        self.log.borrow_mut().calls.push(call);
    }
}

impl Drop for FakePage {
    fn drop(&mut self) {
        self.log.borrow_mut().dropped.push("page");
    }
}

impl Page for FakePage {
    fn title(&self) -> Option<String> {
        self.state.title.borrow().clone()
    }

    fn url(&self) -> Option<Url> {
        self.state.url.borrow().clone()
    }

    fn waits_for_document(&self) -> bool {
        self.state.waiting.get()
    }

    fn loads(&self) -> u64 {
        self.state.loads.get()
    }

    fn load(&self, url: Url) {
        self.record(Call::Load(url));
    }

    fn back(&self) {
        self.record(Call::Back);
    }

    fn forward(&self) {
        self.record(Call::Forward);
    }

    fn reload(&self) {
        self.record(Call::Reload);
    }

    fn scroll(&self, by: Scroll) {
        self.record(Call::Scroll(by));
    }

    fn key(&self, stroke: &KeyStroke) {
        self.record(Call::Key(stroke.clone()));
        self.log.borrow_mut().keys.push((self.pane, stroke.clone()));
    }

    fn click(&self, at: Point) {
        self.record(Call::Click(at));
    }

    fn find_clickables(&self, request: ClickablesRequest) {
        self.record(Call::FindClickables);
        self.log.borrow_mut().clickables_requests.push(request);
    }

    fn find(&self, text: &str) {
        self.record(Call::Find(text.to_owned()));
    }

    fn next_match(&self) {
        self.record(Call::NextMatch);
    }

    fn previous_match(&self) {
        self.record(Call::PreviousMatch);
    }

    fn editing(&self) -> bool {
        self.state.editing.get()
    }

    fn leave_editing(&self) {
        self.record(Call::LeaveEditing);
    }

    fn read_field(&self, request: FieldRequest) {
        self.record(Call::ReadField(request));
    }

    fn write_field(&self, request: FieldRequest, text: &str, focus: bool) {
        self.record(Call::WriteField {
            request,
            text: text.to_owned(),
            focus,
        });
    }
}

pub(crate) struct FakePages(pub Rc<RefCell<PageLog>>);

/// The fake pages refused to open a page.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NoPage;

impl fmt::Display for NoPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no page")
    }
}

impl Drop for FakePages {
    fn drop(&mut self) {
        self.0.borrow_mut().dropped.push("pages");
    }
}

impl Pages for FakePages {
    type Page = FakePage;
    type Error = NoPage;

    fn open(&mut self, pane: PaneId, url: Url) -> Result<FakePage, NoPage> {
        if std::mem::take(&mut self.0.borrow_mut().refuse_next_open) {
            return Err(NoPage);
        }
        let (page, state) = FakePage::new(pane, Rc::clone(&self.0));
        *state.url.borrow_mut() = Some(url.clone());
        let mut log = self.0.borrow_mut();
        log.opened.push((pane, url));
        log.states.push(state);
        Ok(page)
    }

    fn open_requested(&mut self, pane: PaneId, opener: &FakePage) -> Option<FakePage> {
        if std::mem::take(&mut self.0.borrow_mut().refuse_next_open) {
            return None;
        }
        let (page, state) = FakePage::new(pane, Rc::clone(&self.0));
        let mut log = self.0.borrow_mut();
        log.opened_for.push((pane, opener.pane));
        log.states.push(state);
        Some(page)
    }

    fn close(&mut self, page: FakePage) {
        self.0.borrow_mut().closed.push(page.pane);
    }
}

/// The release of the key `stroke` pressed.
pub(crate) fn release(stroke: &KeyStroke) -> KeyStroke {
    KeyStroke {
        pressed: false,
        ..stroke.clone()
    }
}

/// A clickable target of a fixed size whose top-left corner is at `left`, `top`.
pub(crate) fn rect(left: f64, top: f64) -> Rect {
    Rect {
        left,
        top,
        width: 10.0,
        height: 20.0,
    }
}
