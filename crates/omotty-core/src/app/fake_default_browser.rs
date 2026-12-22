//! A default browser for the app's tests, which records what it was asked to show.

use std::cell::RefCell;
use std::rc::Rc;

use crate::port::default_browser::DefaultBrowser;
use crate::port::pages::Url;

/// Keeps every address it was asked to show, shared with the test that drives the app.
#[derive(Default)]
pub(crate) struct FakeDefaultBrowser(pub(crate) Rc<RefCell<Vec<Url>>>);

impl DefaultBrowser for FakeDefaultBrowser {
    fn open(&self, url: &Url) {
        self.0.borrow_mut().push(url.clone());
    }
}
