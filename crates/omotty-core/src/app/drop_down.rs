//! What lies over the strip of columns, brought up and put away by a key.

/// A pane over the strip, which goes on while it is out of sight.
#[derive(Debug)]
pub struct DropDown<P> {
    pane: Option<P>,
    shown: bool,
}

impl<P> Default for DropDown<P> {
    fn default() -> Self {
        Self {
            pane: None,
            shown: false,
        }
    }
}

impl<P> DropDown<P> {
    /// Brings up `pane`, returning the one it takes the place of.
    pub fn open(&mut self, pane: P) -> Option<P> {
        self.shown = true;
        self.pane.replace(pane)
    }

    /// Holds `pane` out of sight, returning the one it takes the place of.
    pub fn hold(&mut self, pane: P) -> Option<P> {
        self.shown = false;
        self.pane.replace(pane)
    }

    /// Brings up the pane put away before, telling whether there is one.
    pub fn bring_up(&mut self) -> bool {
        self.shown = self.pane.is_some();
        self.shown
    }

    /// Puts the pane out of sight, telling whether it was in sight.
    pub fn put_away(&mut self) -> bool {
        std::mem::take(&mut self.shown)
    }

    /// Gives up the pane for good.
    pub fn close(&mut self) -> Option<P> {
        self.shown = false;
        self.pane.take()
    }

    /// The pane while it is in sight.
    pub fn shown(&self) -> Option<&P> {
        self.pane.as_ref().filter(|_| self.shown)
    }

    /// The pane while it is in sight, for working on it.
    pub fn shown_mut(&mut self) -> Option<&mut P> {
        self.pane.as_mut().filter(|_| self.shown)
    }

    /// The pane, in sight or not.
    pub fn held(&self) -> Option<&P> {
        self.pane.as_ref()
    }

    /// The pane, in sight or not, for keeping it up to date.
    pub fn held_mut(&mut self) -> Option<&mut P> {
        self.pane.as_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_held_is_out_of_sight_until_it_is_brought_up() {
        let mut drop_down = DropDown::default();
        assert_eq!(drop_down.hold(1), None);
        assert_eq!((drop_down.shown(), drop_down.held()), (None, Some(&1)));
        assert!(drop_down.bring_up());
        assert_eq!(drop_down.hold(2), Some(1));
        assert_eq!(drop_down.shown(), None);
    }

    #[test]
    fn a_pane_put_away_is_held_and_comes_up_again() {
        let mut drop_down = DropDown::default();
        assert!(!drop_down.bring_up());
        assert_eq!(drop_down.open(1), None);
        assert_eq!(drop_down.shown(), Some(&1));
        assert!(drop_down.put_away());
        assert!(!drop_down.put_away());
        assert_eq!((drop_down.shown(), drop_down.held()), (None, Some(&1)));
        assert!(drop_down.bring_up());
        assert_eq!(drop_down.shown_mut(), Some(&mut 1));
    }

    #[test]
    fn a_closed_pane_is_gone() {
        let mut drop_down = DropDown::default();
        drop_down.open(1);
        assert_eq!(drop_down.close(), Some(1));
        assert_eq!(drop_down.held(), None);
        assert!(!drop_down.bring_up());
    }

    #[test]
    fn a_pane_opened_over_another_hands_that_back() {
        let mut drop_down = DropDown::default();
        drop_down.open(1);
        assert_eq!(drop_down.open(2), Some(1));
        assert_eq!(drop_down.shown(), Some(&2));
    }
}
