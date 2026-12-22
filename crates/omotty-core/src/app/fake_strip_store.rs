//! A strip store for the app's tests, which records what it was asked to keep.

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::strip_app::Past;
use crate::domain::parked_sessions::tests::listed;
use crate::port::strip_store::{Recalled, SavedStrip, StripStore};

/// What a fake store holds, shared with the test that drives the app.
#[derive(Debug, Default)]
pub(crate) struct StoreLog {
    /// What is recalled, until it was.
    pub(crate) recalled: Recalled,
    /// Every strip it was asked to keep.
    pub(crate) kept: Vec<SavedStrip>,
    /// Why nothing can be kept, while that is so.
    pub(crate) refusal: Option<String>,
}

/// Keeps every strip in memory.
#[derive(Default)]
pub(crate) struct FakeStripStore(pub(crate) Rc<RefCell<StoreLog>>);

impl StripStore for FakeStripStore {
    fn recall(&mut self) -> Recalled {
        std::mem::take(&mut self.0.borrow_mut().recalled)
    }

    fn keep(&mut self, strip: &SavedStrip) -> Result<(), String> {
        let mut log = self.0.borrow_mut();
        log.kept.push(strip.clone());
        log.refusal.clone().map_or(Ok(()), Err)
    }
}

/// The `parked` sessions with nothing kept of their columns.
pub(crate) fn left_behind(parked: &[u128]) -> Past {
    Past {
        store: Box::new(FakeStripStore::default()),
        sessions: Some(listed(parked)),
    }
}
