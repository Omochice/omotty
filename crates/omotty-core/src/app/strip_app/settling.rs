//! Keeping up with which pages have come through loading.

use std::time::Instant;

use super::StripApp;
use crate::app::pane::Pane;
use crate::app::settling::{Settling, Stay};
use crate::port::clipboard::Clipboard;
use crate::port::pages::{Page, Pages};
use crate::port::terminals::Terminals;

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Notes where the pages are `now`, each of which settles once its document has been at its address for long enough.
    ///
    /// Called before the columns are kept, and again at [`Self::pages_settle_at`].
    // Asked of the pages rather than told by them, because a page changes its address without an event.
    pub fn settle_pages(&mut self, now: Instant) {
        self.settle_each(|settling, page| {
            if page.waits_for_document() {
                *settling = Settling::Nowhere;
            } else if let Some(stay) = stay(page) {
                settling.follow(stay, now);
            }
        });
    }

    /// Counts every page as settled that is loaded or on its way, as an app that ends in good order was not brought down by any.
    pub fn settle_all_pages(&mut self) {
        self.settle_each(|settling, page| {
            if let Some(stay) = stay(page) {
                *settling = Settling::Settled(stay);
            }
        });
    }

    /// When [`Self::settle_pages`] has something to do next, if nothing happens before.
    pub fn pages_settle_at(&self) -> Option<Instant> {
        let panes = self.workspace.panes();
        let each = panes.filter_map(|pane| match pane {
            Pane::Page { settling, .. } => settling.until(),
            Pane::Terminal { .. } | Pane::Dashboard => None,
        });
        each.min()
    }

    /// Has `settle` change how far each page has come that is not held back.
    fn settle_each(&mut self, settle: impl Fn(&mut Settling, &P::Page)) {
        for pane in self.workspace.panes_mut() {
            if let Pane::Page {
                view,
                control,
                settling,
                ..
            } = pane
                && control.held_back().is_none()
            {
                settle(settling, view);
            }
        }
    }
}

/// Where `page` is or on its way to, once it has an address.
fn stay(page: &impl Page) -> Option<Stay> {
    page.url().map(|url| Stay {
        url,
        loads: page.loads(),
    })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use crate::app::strip_app::rig::{MINUTE, app_with, app_with_pages, open_page, page_states};

    const TEN_SECONDS: Duration = Duration::from_secs(10);

    #[test]
    fn the_first_page_to_settle_says_when_to_look_again() {
        let (mut app, _log) = app_with(&[]);
        let start = Instant::now();
        app.settle_pages(start);
        assert_eq!(app.pages_settle_at(), None);
        let second = Duration::from_secs(1);
        for now in [start, start + second] {
            open_page(&mut app);
            app.settle_pages(now);
        }
        let first = app.pages_settle_at().unwrap();
        assert_eq!(first, start + 10 * second);
        app.settle_pages(first);
        assert_eq!(app.pages_settle_at(), Some(first + second));
        app.settle_pages(first + second);
        assert_eq!(app.pages_settle_at(), None);
    }

    #[test]
    fn a_page_begins_to_settle_only_once_its_document_is_there() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let page = page_states(&pages).remove(0);
        page.waiting.set(true);
        let start = Instant::now();
        app.settle_pages(start);
        assert_eq!(app.pages_settle_at(), None);
        page.waiting.set(false);
        let there = start + MINUTE;
        app.settle_pages(there);
        assert_eq!(app.pages_settle_at(), Some(there + TEN_SECONDS));
    }

    #[test]
    fn a_page_that_is_loaded_again_has_to_settle_anew() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let page = page_states(&pages).remove(0);
        let start = Instant::now();
        app.settle_pages(start);
        app.settle_pages(start + TEN_SECONDS);
        assert_eq!(app.pages_settle_at(), None);
        page.waiting.set(true);
        app.settle_pages(start + MINUTE);
        assert_eq!(app.pages_settle_at(), None);
        page.waiting.set(false);
        app.settle_pages(start + MINUTE);
        assert_eq!(app.pages_settle_at(), Some(start + MINUTE + TEN_SECONDS));
    }

    #[test]
    fn a_page_loaded_again_between_two_looks_at_it_has_to_settle_anew() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let page = page_states(&pages).remove(0);
        let start = Instant::now();
        app.settle_pages(start);
        page.loads.set(1);
        let halfway = start + TEN_SECONDS / 2;
        app.settle_pages(halfway);
        assert_eq!(app.pages_settle_at(), Some(halfway + TEN_SECONDS));
        app.settle_pages(halfway + TEN_SECONDS);
        assert_eq!(app.pages_settle_at(), None);
        page.loads.set(2);
        app.settle_pages(start + MINUTE);
        assert_eq!(app.pages_settle_at(), Some(start + MINUTE + TEN_SECONDS));
    }
}
