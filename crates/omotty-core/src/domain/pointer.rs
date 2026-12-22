//! The buttons of a mouse, and what became of the presses still held.

/// A button of a mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerButton {
    /// The primary button.
    Left,
    /// The secondary button.
    Right,
    /// The wheel pressed as a button.
    Middle,
}

/// What took the press of each button still held, so that it keeps the pointer until the button is let go.
#[derive(Debug)]
pub struct HeldButtons<H>(Vec<(PointerButton, H)>);

impl<H> Default for HeldButtons<H> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<H> HeldButtons<H> {
    /// The earliest button still held and what took its press.
    pub fn first(&self) -> Option<(PointerButton, &H)> {
        self.0.first().map(|(button, holder)| (*button, holder))
    }

    /// Notes that `holder` took the press of `button`.
    pub fn press(&mut self, button: PointerButton, holder: H) {
        match self.0.iter_mut().find(|(held, _)| *held == button) {
            Some(entry) => entry.1 = holder,
            None => self.0.push((button, holder)),
        }
    }

    /// Lets go of `button` and hands back what took its press, if anything did.
    pub fn release(&mut self, button: PointerButton) -> Option<H> {
        let index = self.0.iter().position(|(held, _)| *held == button)?;
        Some(self.0.remove(index).1)
    }

    /// Forgets the presses taken by the holders for which `stays` says no.
    pub fn retain(&mut self, mut stays: impl FnMut(&H) -> bool) {
        self.0.retain(|(_, holder)| stays(holder));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PointerButton::{Left, Middle, Right};

    #[test]
    fn nothing_holds_the_pointer_before_a_press() {
        assert_eq!(HeldButtons::<&str>::default().first(), None);
    }

    #[test]
    fn a_release_names_what_took_its_press_and_lets_go() {
        let mut held = HeldButtons::default();
        held.press(Left, "page");
        assert_eq!(held.first(), Some((Left, &"page")));
        assert_eq!(held.release(Left), Some("page"));
        assert_eq!(held.first(), None);
    }

    #[test]
    fn a_release_without_a_press_names_nothing() {
        let mut held = HeldButtons::default();
        held.press(Left, "page");
        assert_eq!(held.release(Right), None);
        assert_eq!(held.first(), Some((Left, &"page")));
    }

    #[test]
    fn the_earliest_button_still_held_decides_the_holder() {
        let mut held = HeldButtons::default();
        held.press(Left, "first");
        held.press(Middle, "second");
        assert_eq!(held.first(), Some((Left, &"first")));
        held.release(Left);
        assert_eq!(held.first(), Some((Middle, &"second")));
    }

    #[test]
    fn pressing_a_held_button_again_moves_it_to_the_new_holder() {
        let mut held = HeldButtons::default();
        held.press(Left, "first");
        held.press(Left, "second");
        assert_eq!(held.release(Left), Some("second"));
        assert_eq!(held.first(), None);
    }

    #[test]
    fn a_holder_that_is_gone_holds_no_button() {
        let mut held = HeldButtons::default();
        held.press(Left, "closed");
        held.press(Right, "open");
        held.retain(|holder| *holder == "open");
        assert_eq!(held.release(Left), None);
        assert_eq!(held.first(), Some((Right, &"open")));
    }
}
