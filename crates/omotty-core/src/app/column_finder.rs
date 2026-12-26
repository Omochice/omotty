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

/// A list of columns narrowed down by what the user types, one of which is selected.
#[derive(Debug)]
pub struct ColumnFinder {
    candidates: Vec<Candidate>,
    typed: String,
    selection: RowSelection,
}

impl ColumnFinder {
    /// A finder that lists all of `candidates` with the first of them selected.
    pub fn over(candidates: Vec<Candidate>) -> Self {
        Self {
            candidates,
            typed: String::new(),
            selection: RowSelection::default(),
        }
    }

    /// The text typed so far.
    pub fn typed(&self) -> &str {
        &self.typed
    }

    /// Lists the columns whose name holds every word of `typed`, whatever the case, and selects the first unless `typed` is what was typed already.
    pub fn narrow(&mut self, typed: String) {
        if typed != self.typed {
            self.typed = typed;
            self.selection = RowSelection::default();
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

    /// Moves the selection on the vertical arrows and on Ctrl+N and Ctrl+P.
    pub fn key(&mut self, chord: Chord<'_>) {
        if let Some(step) = Step::of(chord) {
            self.step(step);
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
