//! Whether an element that a page made editable holds the focus.

use std::cell::Cell;

/// Whether an element that a page made editable holds the focus, as far as the page has told.
#[derive(Debug, Default)]
pub struct EditableFocus {
    held: Cell<bool>,
    latest: Cell<Question>,
}

/// Which question about the focus an answer belongs to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Question(u64);

impl EditableFocus {
    /// Whether such an element holds the focus.
    pub fn held(&self) -> bool {
        self.held.get()
    }

    /// Takes note that the page is asked, and returns what its answer is to come with.
    pub fn asked(&self) -> Question {
        let Question(number) = self.latest.get();
        self.latest.set(Question(number + 1));
        self.latest.get()
    }

    /// Takes note of what the page answered to `question`, unless something newer is known or on its way.
    pub fn answered(&self, question: Question, held: bool) {
        if question == self.latest.get() {
            self.held.set(held);
        }
    }

    /// Takes note that the focus was taken from whatever held it.
    pub fn released(&self) {
        // An answer that is still on its way tells of the time before.
        self.asked();
        self.held.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_element_holds_the_focus_until_it_is_released() {
        let focus = EditableFocus::default();
        assert!(!focus.held());
        focus.answered(focus.asked(), true);
        assert!(focus.held());
        focus.released();
        assert!(!focus.held());
    }

    #[test]
    fn an_answer_from_before_the_release_does_not_undo_it() {
        let focus = EditableFocus::default();
        let question = focus.asked();
        focus.released();
        focus.answered(question, true);
        assert!(!focus.held());
    }

    #[test]
    fn only_the_answer_to_the_last_question_counts() {
        let focus = EditableFocus::default();
        let first = focus.asked();
        let last = focus.asked();
        focus.answered(last, false);
        focus.answered(first, true);
        assert!(!focus.held());
    }
}
