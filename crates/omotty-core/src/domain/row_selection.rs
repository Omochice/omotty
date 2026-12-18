/// Which row of a list is selected, kept valid as the list grows and shrinks.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RowSelection {
    index: usize,
}

impl RowSelection {
    /// The selected row of a list of `len` rows, or `None` for an empty list.
    pub fn index(self, len: usize) -> Option<usize> {
        let last = len.checked_sub(1)?;
        Some(self.index.min(last))
    }

    /// Selects the row at `index`.
    pub fn select(&mut self, index: usize) {
        self.index = index;
    }

    /// Selects the next row of a list of `len` rows, staying put at the last.
    pub fn down(&mut self, len: usize) {
        if let Some(index) = self.index(len) {
            self.index = (index + 1).min(len - 1);
        }
    }

    /// Selects the previous row of a list of `len` rows, staying put at the first.
    pub fn up(&mut self, len: usize) {
        if let Some(index) = self.index(len) {
            self.index = index.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_stops_at_the_first_and_last_rows() {
        let mut selection = RowSelection::default();
        assert_eq!(selection.index(3), Some(0));
        selection.up(3);
        assert_eq!(selection.index(3), Some(0));
        selection.down(3);
        selection.down(3);
        assert_eq!(selection.index(3), Some(2));
        selection.down(3);
        assert_eq!(selection.index(3), Some(2));
        selection.up(3);
        assert_eq!(selection.index(3), Some(1));
    }

    #[test]
    fn a_shrinking_list_moves_the_selection_onto_its_last_row() {
        let mut selection = RowSelection::default();
        selection.down(3);
        selection.down(3);
        assert_eq!(selection.index(1), Some(0));
        selection.up(1);
        assert_eq!(selection.index(3), Some(0));
    }

    #[test]
    fn an_empty_list_has_no_selection() {
        let mut selection = RowSelection::default();
        selection.down(0);
        assert_eq!(selection.index(0), None);
    }
}
