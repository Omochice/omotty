//! Finding a column by a part of what it goes by.

use crate::domain::pane_id::PaneId;
use crate::domain::row_selection::RowSelection;
use crate::domain::strip_keys::{Chord, Modifiers};

/// A column that can be found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Names the column.
    pub pane: PaneId,
    /// The number the column is jumped to by, counted from 1.
    pub number: usize,
    /// What the column goes by, on one line.
    pub name: String,
}

/// One move of the selection.
#[derive(Debug, Clone, Copy)]
enum Step {
    Up,
    Down,
}

impl Step {
    /// The move `chord` asks for, if any.
    fn of(chord: Chord<'_>) -> Option<Self> {
        const CONTROL: Modifiers = Modifiers {
            control: true,
            alt: false,
            shift: false,
            platform: false,
            function: false,
        };
        let plain = chord.modifiers == Modifiers::default();
        let control = chord.modifiers == CONTROL;
        match chord.key {
            "down" if plain => Some(Self::Down),
            "up" if plain => Some(Self::Up),
            "n" if control => Some(Self::Down),
            "p" if control => Some(Self::Up),
            _ => None,
        }
    }
}

/// Whether `chord` is Enter as the text takes it, which Control and Command keep from it.
fn submits(chord: Chord<'_>) -> bool {
    chord.key == "enter" && !chord.modifiers.control && !chord.modifiers.platform
}

/// A list of columns narrowed down by what the user types, one of which is selected.
#[derive(Debug)]
pub struct ColumnFinder {
    candidates: Vec<Candidate>,
    typed: String,
    selection: RowSelection,
    /// The moves since the last key that may have changed the text.
    // Text comes with the next frame but keys at once, so the moves made after it was typed have to be made again in the list it leaves.
    steps: Vec<Step>,
    submitted: bool,
}

impl ColumnFinder {
    /// A finder that lists all of `candidates` with the first of them selected.
    pub fn over(candidates: Vec<Candidate>) -> Self {
        Self {
            candidates,
            typed: String::new(),
            selection: RowSelection::default(),
            steps: Vec::new(),
            submitted: false,
        }
    }

    /// The text typed so far.
    pub fn typed(&self) -> &str {
        &self.typed
    }

    /// Lists the columns whose name holds every word of `typed`, whatever the case, and selects the first unless `typed` is what was typed already.
    ///
    /// The keys pressed since the last call count in the order they were pressed, before or after what was typed.
    pub fn narrow(&mut self, typed: String) {
        self.submitted = false;
        let steps = std::mem::take(&mut self.steps);
        if typed != self.typed {
            self.typed = typed;
            self.selection = RowSelection::default();
            for step in steps {
                self.step(step);
            }
        }
    }

    /// The columns listed, from top to bottom.
    pub fn matches(&self) -> Vec<&Candidate> {
        let typed = self.typed.to_lowercase();
        let words: Vec<&str> = typed.split_whitespace().collect();
        self.candidates
            .iter()
            .filter(|candidate| {
                let name = candidate.name.to_lowercase();
                words.iter().all(|word| name.contains(word))
            })
            .collect()
    }

    /// The position of the selected column among [`Self::matches`], or `None` when none are listed.
    pub fn selected(&self) -> Option<usize> {
        self.selection.index(self.matches().len())
    }

    /// The selected column.
    pub fn picked(&self) -> Option<PaneId> {
        let matches = self.matches();
        let index = self.selection.index(matches.len())?;
        Some(matches[index].pane)
    }

    /// Whether Enter was pressed since the last [`Self::narrow`], after which no key changes what is picked.
    pub fn is_submitted(&self) -> bool {
        self.submitted
    }

    /// Moves the selection on the vertical arrows and on Ctrl+N and Ctrl+P, unless [`Self::is_submitted`].
    pub fn key(&mut self, chord: Chord<'_>) {
        if self.submitted {
            return;
        }
        match Step::of(chord) {
            Some(step) => {
                self.step(step);
                self.steps.push(step);
            }
            None if submits(chord) => self.submitted = true,
            None => self.steps.clear(),
        }
    }

    fn step(&mut self, step: Step) {
        let len = self.matches().len();
        match step {
            Step::Up => self.selection.up(len),
            Step::Down => self.selection.down(len),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::pane_id::PaneIds;

    const NAMES: [&str; 3] = [
        "working · claude · ~/src/felis",
        "Felis · https://felis.example/",
        "~/notes",
    ];

    fn finder() -> (ColumnFinder, Vec<PaneId>) {
        let mut ids = PaneIds::default();
        let candidates: Vec<Candidate> = NAMES
            .iter()
            .zip(1..)
            .map(|(name, number)| Candidate {
                pane: ids.allocate(),
                number,
                name: (*name).to_owned(),
            })
            .collect();
        let panes = candidates.iter().map(|candidate| candidate.pane).collect();
        (ColumnFinder::over(candidates), panes)
    }

    fn numbers(finder: &ColumnFinder) -> Vec<usize> {
        finder.matches().iter().map(|found| found.number).collect()
    }

    fn press(finder: &mut ColumnFinder, control: bool, key: &str) {
        let modifiers = Modifiers {
            control,
            ..Modifiers::default()
        };
        finder.key(Chord::new(modifiers, key));
    }

    #[test]
    fn every_column_is_listed_until_something_is_typed() {
        let (finder, panes) = finder();
        assert_eq!(numbers(&finder), [1, 2, 3]);
        assert_eq!(finder.picked(), Some(panes[0]));
    }

    #[test]
    fn typing_leaves_the_columns_that_hold_every_word_in_any_case() {
        let (mut finder, _) = finder();
        for (typed, left) in [
            ("FELIS", &[1, 2][..]),
            ("felis claude", &[1]),
            (" notes ", &[3]),
            ("https", &[2]),
            ("nowhere", &[]),
        ] {
            finder.narrow(typed.to_owned());
            assert_eq!(numbers(&finder), left, "{typed}");
        }
        assert_eq!(finder.selected(), None);
        assert_eq!(finder.picked(), None);
    }

    #[test]
    fn the_arrows_and_ctrl_n_and_ctrl_p_move_the_selection_within_the_list() {
        let (mut finder, panes) = finder();
        press(&mut finder, false, "up");
        assert_eq!(finder.selected(), Some(0));
        press(&mut finder, false, "down");
        press(&mut finder, true, "n");
        press(&mut finder, true, "n");
        assert_eq!(finder.picked(), Some(panes[2]));
        press(&mut finder, true, "p");
        assert_eq!(finder.selected(), Some(1));
        press(&mut finder, false, "n");
        assert_eq!(finder.selected(), Some(1));
    }

    /// Presses `keys` in turn and hands over the `typed` text with the frame after them.
    fn in_one_frame(finder: &mut ColumnFinder, keys: &[&str], typed: &str) {
        for key in keys {
            press(finder, false, key);
        }
        finder.narrow(typed.to_owned());
    }

    #[test]
    fn keys_of_one_frame_count_in_the_order_they_were_pressed() {
        for (keys, typed, selected) in [
            (&["f", "down"][..], "f", 1),
            (&["down", "f"], "f", 0),
            (&["f", "down", "e", "down"], "fe", 1),
            (&["f", "down", "down", "up"], "f", 0),
            (&["f", "down", "enter"], "f", 1),
            (&["f", "enter", "down"], "f", 0),
            (&["down", "enter", "down"], "", 1),
        ] {
            let (mut finder, _) = finder();
            in_one_frame(&mut finder, keys, typed);
            assert_eq!(finder.selected(), Some(selected), "{keys:?}");
        }
    }

    #[test]
    fn moves_of_an_earlier_frame_do_not_count_for_text_typed_since() {
        let (mut finder, _) = finder();
        in_one_frame(&mut finder, &["down"], "");
        assert_eq!(finder.selected(), Some(1));
        finder.narrow("felis".to_owned());
        assert_eq!(finder.selected(), Some(0));
    }

    #[test]
    fn an_enter_that_picked_nothing_leaves_the_arrows_working() {
        let (mut finder, _) = finder();
        in_one_frame(&mut finder, &["enter"], "");
        press(&mut finder, false, "down");
        assert_eq!(finder.selected(), Some(1));
    }

    #[test]
    fn typing_selects_the_first_match_and_typing_nothing_new_keeps_the_selection() {
        let (mut finder, panes) = finder();
        press(&mut finder, false, "down");
        finder.narrow(String::new());
        assert_eq!(finder.picked(), Some(panes[1]));
        finder.narrow("felis".to_owned());
        assert_eq!(finder.picked(), Some(panes[0]));
    }
}
