//! Terminals that record what the pointer asks of them, for the tests that drive the app without a daemon.

use std::cell::RefCell;
use std::rc::Rc;

use crate::domain::font_size::FontSize;
use crate::domain::key_stroke::KeyStroke;
use crate::domain::links::Link;
use crate::domain::pane_id::PaneId;
use crate::domain::screen_text::ScreenText;
use crate::domain::scroll::{PromptJump, Scroll};
use crate::port::terminals::{History, PasteTooLong, Start, Terminal, Terminals};

/// What the fake terminals were asked to do, shared with the test that drives the app.
#[derive(Debug, Default)]
pub(crate) struct TerminalLog {
    pub opened: Vec<PaneId>,
}

pub(crate) struct FakeTerminal {
    session: Option<u128>,
}

impl Terminal for FakeTerminal {
    fn session(&self) -> Option<u128> {
        self.session
    }

    fn key(&self, _: &KeyStroke) {}

    fn paste(&self, _: String) -> Result<(), PasteTooLong> {
        Ok(())
    }

    fn scroll(&self, _: Scroll) {}

    fn jump_to_prompt(&self, _: PromptJump) {}

    fn snapshot(&mut self) -> ScreenText {
        ScreenText::default()
    }

    fn marked_links(&self) -> Vec<Link> {
        Vec::new()
    }

    fn read_history(&self) {}

    fn take_history(&mut self) -> Option<History> {
        None
    }

    fn set_font_size(&mut self, _: FontSize) {}
}

pub(crate) struct FakeTerminals(pub Rc<RefCell<TerminalLog>>);

/// The fake terminals never refuse to open one.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Never {}

impl Terminals for FakeTerminals {
    type Terminal = FakeTerminal;
    type Error = Never;

    fn open(&mut self, pane: PaneId, start: Start, _: FontSize) -> Result<FakeTerminal, Never> {
        self.0.borrow_mut().opened.push(pane);
        Ok(FakeTerminal {
            session: match start {
                Start::Attach(session) => Some(session),
                Start::Create { .. } | Start::Run { .. } => None,
            },
        })
    }

    fn destroy(&mut self, _: &FakeTerminal) {}
}
