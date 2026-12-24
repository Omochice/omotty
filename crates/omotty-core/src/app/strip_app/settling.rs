//! Keeping up with which pages have come through loading.

use std::time::Instant;

use super::StripApp;
use crate::app::pane::Pane;
use crate::app::settling::Settling;
use crate::port::clipboard::Clipboard;
use crate::port::pages::{Page, Pages};
use crate::port::terminals::Terminals;

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Notes where the pages are `now`, each of which settles once it has been at its address for long enough.
    ///
    /// Called before the columns are kept, and again at [`Self::pages_settle_at`].
    // Asked of the pages rather than told by them, because a page changes its address without an event.
    pub fn settle_pages(&mut self, now: Instant) {
        self.settle_each(|settling, page| {
            if let Some(url) = page.url() {
                settling.follow(url, now);
            }
        });
    }

    /// Counts every page as settled that is loaded, as an app that ends in good order was not brought down by any.
    pub fn settle_all_pages(&mut self) {
        self.settle_each(|settling, page| {
            if let Some(url) = page.url() {
                *settling = Settling::Settled(url);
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
            {
                control.arrive(view.as_ref());
                if control.held_back().is_none() {
                    settle(settling, view);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use crate::app::strip_app::rig::{app_with_pages, home, open_page, page_states};

    #[test]
    fn the_first_page_to_settle_says_when_to_look_again() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_page(&mut app);
        let start = Instant::now();
        app.settle_pages(start);
        assert_eq!(app.pages_settle_at(), None);
        let second = Duration::from_secs(1);
        for (page, now) in page_states(&pages).iter().zip([start, start + second]) {
            *page.url.borrow_mut() = Some(home());
            app.settle_pages(now);
        }
        let first = app.pages_settle_at().unwrap();
        assert_eq!(first, start + 10 * second);
        app.settle_pages(first);
        assert_eq!(app.pages_settle_at(), Some(first + second));
        app.settle_pages(first + second);
        assert_eq!(app.pages_settle_at(), None);
    }
}
