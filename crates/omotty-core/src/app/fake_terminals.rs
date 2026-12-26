//! Terminals that record what the pointer asks of them, for the tests that drive the app without a daemon.

use std::cell::RefCell;
use std::rc::Rc;

use crate::domain::font_size::FontSize;
use crate::domain::key_stroke::KeyStroke;
use crate::domain::links::Link;
use crate::domain::mouse_report::MouseReport;
use crate::domain::pane_id::PaneId;
use crate::domain::screen_text::ScreenText;
use crate::domain::scroll::{PromptJump, Scroll};
use crate::port::terminals::{History, Modes, PagerKey, PasteTooLong, Start, Terminal, Terminals};

/// What the fake terminals were asked to do, shared with the test that drives the app.
#[derive(Debug, Default)]
pub(crate) struct TerminalLog {
    pub opened: Vec<PaneId>,
    /// What the terminals were asked to do, with the terminal asked.
    pub calls: Vec<(PaneId, Call)>,
    /// What the program in every terminal has made of it.
    pub modes: Modes,
    /// Whether every terminal is scrolled back.
    pub scrolled_back: bool,
    /// What every terminal has on screen when its snapshot is taken.
    pub screen: ScreenText,
    /// What every terminal showed before and has on screen, for it to read.
    pub history: Option<History>,
}

/// One thing a fake terminal was asked to do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Call {
    Scroll(Scroll),
    ScrollLines(i32),
    Paste(String),
    PagerKey(PagerKey, u32),
    Mouse(MouseReport),
}

pub(crate) struct FakeTerminal {
    pane: PaneId,
    session: Option<u128>,
    log: Rc<RefCell<TerminalLog>>,
}

impl FakeTerminal {
    fn record(&self, call: Call) {
        self.log.borrow_mut().calls.push((self.pane, call));
    }
}

impl Terminal for FakeTerminal {
    fn session(&self) -> Option<u128> {
        self.session
    }

    fn modes(&self) -> Modes {
        self.log.borrow().modes
    }

    fn scrolled_back(&self) -> bool {
        self.log.borrow().scrolled_back
    }

    fn key(&self, _: &KeyStroke) {}

    fn press_pager_key(&self, key: PagerKey, times: u32) {
        self.record(Call::PagerKey(key, times));
    }

    fn report_mouse(&self, report: MouseReport) {
        self.record(Call::Mouse(report));
    }

    fn paste(&self, text: String) -> Result<(), PasteTooLong> {
        self.record(Call::Paste(text));
        Ok(())
    }

    fn scroll(&self, scroll: Scroll) {
        self.record(Call::Scroll(scroll));
    }

    fn scroll_lines(&self, lines: i32) {
        self.record(Call::ScrollLines(lines));
    }

    fn jump_to_prompt(&self, _: PromptJump) {}

    fn snapshot(&mut self) -> ScreenText {
        self.log.borrow().screen.clone()
    }

    fn marked_links(&self) -> Vec<Link> {
        Vec::new()
    }

    fn read_history(&self) {}

    fn take_history(&mut self) -> Option<History> {
        self.log.borrow().history.clone()
    }

    fn keep_screen(&mut self) {}

    fn keep_history(&mut self) {}

    fn take_up_history(&mut self) {}

    fn set_font_size(&mut self, _: FontSize) {}
}

pub(crate) struct FakeTerminals(pub Rc<RefCell<TerminalLog>>);

/// The fake terminals never refuse to open one.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Never {}

impl std::fmt::Display for Never {
    fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {}
    }
}

impl Terminals for FakeTerminals {
    type Terminal = FakeTerminal;
    type Error = Never;

    fn open(&mut self, pane: PaneId, start: Start, _: FontSize) -> Result<FakeTerminal, Never> {
        self.0.borrow_mut().opened.push(pane);
        Ok(FakeTerminal {
            pane,
            log: Rc::clone(&self.0),
            session: match start {
                Start::Attach(session) => Some(session),
                Start::Create { .. } | Start::Run { .. } => None,
            },
        })
    }

    fn destroy(&mut self, _: u128) {}

    fn destroy_once_known(&mut self, _: FakeTerminal) {}
}
