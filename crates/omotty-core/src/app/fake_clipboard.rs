//! A clipboard for the app's tests, which records what it was given and hands out what it was told to hold.

use std::cell::RefCell;
use std::rc::Rc;

use crate::port::clipboard::Clipboard;

/// What the fake clipboard was given and holds, shared with the test that drives it.
#[derive(Default)]
pub(crate) struct ClipboardLog {
    pub(crate) copied: Vec<String>,
    pub(crate) holds: Option<String>,
    pub(crate) refuse_next: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Unreachable;

pub(crate) struct FakeClipboard(pub(crate) Rc<RefCell<ClipboardLog>>);

impl Clipboard for FakeClipboard {
    type Error = Unreachable;

    fn copy(&mut self, text: &str) -> Result<(), Unreachable> {
        let mut log = self.0.borrow_mut();
        if std::mem::take(&mut log.refuse_next) {
            return Err(Unreachable);
        }
        log.copied.push(text.to_owned());
        Ok(())
    }

    fn paste(&mut self) -> Result<Option<String>, Unreachable> {
        let mut log = self.0.borrow_mut();
        if std::mem::take(&mut log.refuse_next) {
            return Err(Unreachable);
        }
        Ok(log.holds.clone())
    }
}
