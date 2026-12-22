//! What lies over the strip of columns, brought up and put away by a key.

/// The panes over the strip, of which at most one is in sight and which go on while they are not.
#[derive(Debug)]
pub struct DropDown<P> {
    shell: Option<P>,
    editor: Option<P>,
    shown: Option<Slot>,
}

/// What a pane over the strip is there for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// The user's own use.
    Shell,
    /// Editing a text taken from elsewhere in the window.
    Editor,
}

impl<P> Default for DropDown<P> {
    fn default() -> Self {
        Self {
            shell: None,
            editor: None,
            shown: None,
        }
    }
}

impl<P> DropDown<P> {
    /// Brings up `pane` in `slot`, returning the one it takes the place of.
    pub fn open(&mut self, slot: Slot, pane: P) -> Option<P> {
        self.shown = Some(slot);
        self.slot_mut(slot).replace(pane)
    }

    /// Holds `pane` in `slot` out of sight, returning the one it takes the place of.
    pub fn hold(&mut self, slot: Slot, pane: P) -> Option<P> {
        self.shown.take_if(|shown| *shown == slot);
        self.slot_mut(slot).replace(pane)
    }

    /// Brings up the pane in `slot`, telling whether there is one.
    pub fn bring_up(&mut self, slot: Slot) -> bool {
        let held = self.held(slot).is_some();
        if held {
            self.shown = Some(slot);
        }
        held
    }

    /// Puts the pane in sight out of it, telling whether there was one.
    pub fn put_away(&mut self) -> bool {
        self.shown.take().is_some()
    }

    /// Gives up the pane in `slot` for good.
    pub fn close(&mut self, slot: Slot) -> Option<P> {
        self.shown.take_if(|shown| *shown == slot);
        self.slot_mut(slot).take()
    }

    /// Where the pane in sight is.
    pub fn shown_slot(&self) -> Option<Slot> {
        self.shown
    }

    /// The pane in sight.
    pub fn shown(&self) -> Option<&P> {
        self.held(self.shown?)
    }

    /// The pane in sight, for working on it.
    pub fn shown_mut(&mut self) -> Option<&mut P> {
        self.slot_mut(self.shown?).as_mut()
    }

    /// The pane in `slot`, in sight or not.
    pub fn held(&self, slot: Slot) -> Option<&P> {
        match slot {
            Slot::Shell => self.shell.as_ref(),
            Slot::Editor => self.editor.as_ref(),
        }
    }

    /// The slot of the first pane matching `wanted`, in sight or not.
    pub fn slot_where(&self, wanted: impl Fn(&P) -> bool) -> Option<Slot> {
        let mut panes = self.panes();
        panes.find(|(_, pane)| wanted(pane)).map(|(slot, _)| slot)
    }

    /// Every pane with its slot, in sight or not.
    pub fn panes(&self) -> impl Iterator<Item = (Slot, &P)> {
        let shell = self.shell.iter().map(|pane| (Slot::Shell, pane));
        shell.chain(self.editor.iter().map(|pane| (Slot::Editor, pane)))
    }

    /// Every pane with its slot, in sight or not, for keeping it up to date.
    pub fn panes_mut(&mut self) -> impl Iterator<Item = (Slot, &mut P)> {
        let shell = self.shell.iter_mut().map(|pane| (Slot::Shell, pane));
        shell.chain(self.editor.iter_mut().map(|pane| (Slot::Editor, pane)))
    }

    fn slot_mut(&mut self, slot: Slot) -> &mut Option<P> {
        match slot {
            Slot::Shell => &mut self.shell,
            Slot::Editor => &mut self.editor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_held_is_out_of_sight_until_it_is_brought_up() {
        let mut drop_down = DropDown::default();
        assert_eq!(drop_down.hold(Slot::Shell, 1), None);
        assert_eq!(drop_down.shown(), None);
        assert_eq!(drop_down.held(Slot::Shell), Some(&1));
        assert!(drop_down.bring_up(Slot::Shell));
        assert_eq!(drop_down.hold(Slot::Shell, 2), Some(1));
        assert_eq!(drop_down.shown(), None);
    }

    #[test]
    fn a_pane_put_away_is_held_and_comes_up_again() {
        let mut drop_down = DropDown::default();
        assert!(!drop_down.bring_up(Slot::Shell));
        assert_eq!(drop_down.open(Slot::Shell, 1), None);
        assert_eq!(drop_down.shown(), Some(&1));
        assert!(drop_down.put_away());
        assert!(!drop_down.put_away());
        assert_eq!(drop_down.shown(), None);
        assert!(drop_down.bring_up(Slot::Shell));
        assert_eq!(drop_down.shown_mut(), Some(&mut 1));
    }

    #[test]
    fn a_closed_pane_is_gone_and_another_can_be_opened() {
        let mut drop_down = DropDown::default();
        drop_down.open(Slot::Shell, 1);
        assert_eq!(drop_down.close(Slot::Shell), Some(1));
        assert_eq!(drop_down.shown_slot(), None);
        assert_eq!(drop_down.held(Slot::Shell), None);
        assert!(!drop_down.bring_up(Slot::Shell));
        drop_down.open(Slot::Shell, 2);
        assert_eq!(drop_down.shown(), Some(&2));
    }

    #[test]
    fn one_pane_comes_up_in_front_of_the_other_and_leaves_it_as_it_is() {
        let mut drop_down = DropDown::default();
        drop_down.open(Slot::Shell, 1);
        drop_down.open(Slot::Editor, 2);
        assert_eq!(drop_down.shown_slot(), Some(Slot::Editor));
        assert_eq!(drop_down.hold(Slot::Shell, 3), Some(1));
        assert_eq!(drop_down.shown(), Some(&2));
        let panes: Vec<_> = drop_down.panes().collect();
        assert_eq!(panes, [(Slot::Shell, &3), (Slot::Editor, &2)]);
        assert_eq!(drop_down.slot_where(|pane| *pane == 2), Some(Slot::Editor));
        assert_eq!(drop_down.slot_where(|pane| *pane == 1), None);
        assert_eq!(drop_down.close(Slot::Shell), Some(3));
        assert_eq!(drop_down.shown(), Some(&2));
        assert!(!drop_down.bring_up(Slot::Shell));
        assert_eq!(drop_down.shown(), Some(&2));
    }
}
