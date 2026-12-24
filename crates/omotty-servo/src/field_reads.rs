//! When a page is asked for the text of a field.

use std::cell::Cell;

use omotty_core::port::pages::FieldRequest;

/// Holds a request for the text of a field back until the page is done with the clicks and keys it was sent before.
///
/// Those are named by an `E`.
// Servo holds clicks and keys back until the next frame but no script, so a page asked right away would answer without the letters typed last.
pub struct FieldReads<E> {
    /// The click or key sent last, while the page is not done with it.
    // Waiting for each of them instead would have one that was lost with its document hold back every request from then on.
    under_way: Cell<Option<E>>,
    held_back: Cell<Option<FieldRequest>>,
}

impl<E> Default for FieldReads<E> {
    fn default() -> Self {
        Self {
            under_way: Cell::new(None),
            held_back: Cell::new(None),
        }
    }
}

impl<E: Copy + PartialEq> FieldReads<E> {
    /// Takes note that the page was sent `event`.
    pub fn sent(&self, event: E) {
        self.under_way.set(Some(event));
    }

    /// Returns `request` when the page can be sent it now, and holds it back otherwise.
    pub fn ask(&self, request: FieldRequest) -> Option<FieldRequest> {
        if self.under_way.get().is_none() {
            return Some(request);
        }
        self.held_back.set(Some(request));
        None
    }

    /// Takes note that the page is done with `event`, and returns the request to send now, if one was held back.
    pub fn handled(&self, event: E) -> Option<FieldRequest> {
        if self.under_way.get() != Some(event) {
            return None;
        }
        self.forget_events()
    }

    /// Takes note that the page will not tell of anything it was sent, and returns the request to send now, if one was held back.
    pub fn forget_events(&self) -> Option<FieldRequest> {
        self.under_way.set(None);
        self.held_back.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> FieldRequest {
        FieldRequest::default()
    }

    #[test]
    fn a_page_that_is_done_with_everything_is_asked_at_once() {
        let reads = FieldReads::default();
        assert_eq!(reads.ask(request()), Some(request()));
        reads.sent(1);
        assert_eq!(reads.handled(1), None);
        assert_eq!(reads.ask(request()), Some(request()));
    }

    #[test]
    fn a_page_is_asked_once_it_is_done_with_the_last_key() {
        let reads = FieldReads::default();
        reads.sent(1);
        reads.sent(2);
        assert_eq!(reads.ask(request()), None);
        assert_eq!(reads.handled(1), None);
        assert_eq!(reads.handled(2), Some(request()));
        assert_eq!(reads.forget_events(), None);
    }

    #[test]
    fn a_key_that_is_lost_with_its_document_holds_nothing_back_for_good() {
        let reads = FieldReads::default();
        reads.sent(1);
        assert_eq!(reads.ask(request()), None);
        assert_eq!(reads.forget_events(), Some(request()));
        reads.sent(2);
        reads.sent(3);
        assert_eq!(reads.handled(3), None);
        assert_eq!(reads.ask(request()), Some(request()));
    }
}
