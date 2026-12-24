//! Whether an element that a page made editable holds the focus.

use std::cell::Cell;

/// Whether an element that a page made editable holds the focus, as far as the page has told.
#[derive(Debug, Default)]
pub struct EditableFocus {
    held: Cell<bool>,
}

impl EditableFocus {
    /// Whether such an element holds the focus.
    pub fn held(&self) -> bool {
        self.held.get()
    }

    /// Takes note of what the page answered.
    pub fn answered(&self, held: bool) {
        self.held.set(held);
    }

    /// Takes note that the focus was taken from whatever held it.
    pub fn released(&self) {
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
        focus.answered(true);
        assert!(focus.held());
        focus.released();
        assert!(!focus.held());
    }
}
