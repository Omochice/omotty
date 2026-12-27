//! An editor for the app's tests, which writes what the test has it write.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use crate::port::editor::{Draft, Editor};
use crate::port::terminals::Command;

/// What a fake editor was given and gives back, shared with the test that drives the app.
#[derive(Debug, Default)]
pub(crate) struct EditorLog {
    /// Every text it was given.
    pub(crate) begun: Vec<String>,
    /// What the text given last has become.
    pub(crate) saved: String,
    /// Why it takes no text and gives none back, while that is so.
    pub(crate) refusal: Option<String>,
    /// Every draft that was removed.
    pub(crate) discarded: Vec<Draft>,
}

/// Keeps every draft in memory.
#[derive(Default)]
pub(crate) struct FakeEditor(pub(crate) Rc<RefCell<EditorLog>>);

/// The draft of the text given as the `nth`, counted from 1.
pub(crate) fn draft(nth: usize) -> Draft {
    let path = PathBuf::from(format!("/drafts/{nth}"));
    Draft {
        command: Command {
            program: "edit".to_owned(),
            args: vec![path.display().to_string()],
        },
        path,
    }
}

impl Editor for FakeEditor {
    fn begin(&mut self, text: &str) -> Result<Draft, String> {
        let mut log = self.0.borrow_mut();
        if let Some(refusal) = &log.refusal {
            return Err(refusal.clone());
        }
        log.begun.push(text.to_owned());
        log.saved = text.to_owned();
        Ok(draft(log.begun.len()))
    }

    fn read(&self, _: &Draft) -> Result<String, String> {
        let log = self.0.borrow();
        log.refusal
            .clone()
            .map_or_else(|| Ok(log.saved.clone()), Err)
    }

    fn discard(&mut self, draft: Draft) {
        self.0.borrow_mut().discarded.push(draft);
    }
}
