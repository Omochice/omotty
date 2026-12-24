//! What a page is asked for once it is done with the clicks and keys it was sent before.

use std::cell::Cell;

/// Holds a request of the kind `R` back until the page is done with the clicks and keys it was sent before.
///
/// Those are named by an `E`.
// Servo holds clicks and keys back until the next frame but no script, so a page asked right away would answer without the letters typed last.
pub struct AfterInput<E, R> {
    /// The click or key sent last, while the page is not done with it.
    // Waiting for each of them instead would have one that was lost with its document hold back every request from then on.
    under_way: Cell<Option<E>>,
    held_back: Cell<Option<R>>,
}

impl<E, R> Default for AfterInput<E, R> {
    fn default() -> Self {
        Self {
            under_way: Cell::new(None),
            held_back: Cell::new(None),
        }
    }
}

impl<E: Copy + PartialEq, R> AfterInput<E, R> {
    /// Takes note that the page was sent `event`.
    pub fn sent(&self, event: E) {
        self.under_way.set(Some(event));
    }

    /// Returns `request` when the page can be sent it now, and holds it back otherwise.
    pub fn ask(&self, request: R) -> Option<R> {
        if self.under_way.get().is_none() {
            return Some(request);
        }
        self.held_back.set(Some(request));
        None
    }

    /// Takes note that the page is done with `event`, and returns the request to send now, if one was held back.
    pub fn handled(&self, event: E) -> Option<R> {
        if self.under_way.get() != Some(event) {
            return None;
        }
        self.forget_events()
    }

    /// Takes note that the page will not tell of anything it was sent, and returns the request to send now, if one was held back.
    pub fn forget_events(&self) -> Option<R> {
        self.under_way.set(None);
        self.held_back.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_is_done_with_everything_is_asked_at_once() {
        let after = AfterInput::default();
        assert_eq!(after.ask("read"), Some("read"));
        after.sent(1);
        assert_eq!(after.handled(1), None);
        assert_eq!(after.ask("read"), Some("read"));
    }

    #[test]
    fn a_page_is_asked_once_it_is_done_with_the_last_key() {
        let after = AfterInput::default();
        after.sent(1);
        after.sent(2);
        assert_eq!(after.ask("read"), None);
        assert_eq!(after.handled(1), None);
        assert_eq!(after.handled(2), Some("read"));
        assert_eq!(after.forget_events(), None);
    }

    #[test]
    fn a_key_that_is_lost_with_its_document_holds_nothing_back_for_good() {
        let after = AfterInput::default();
        after.sent(1);
        assert_eq!(after.ask("read"), None);
        assert_eq!(after.forget_events(), Some("read"));
        after.sent(2);
        after.sent(3);
        assert_eq!(after.handled(3), None);
        assert_eq!(after.ask("read"), Some("read"));
    }
}
