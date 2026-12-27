//! A notifier for the app's tests, which records what it was asked to raise.

use std::cell::RefCell;
use std::rc::Rc;

use crate::port::notifier::{Notification, Notifier};

/// Keeps every notification it was asked to raise, shared with the test that drives the app.
#[derive(Default)]
pub(crate) struct FakeNotifier(pub(crate) Rc<RefCell<Vec<Notification>>>);

impl Notifier for FakeNotifier {
    fn notify(&self, notification: &Notification) {
        self.0.borrow_mut().push(notification.clone());
    }
}
