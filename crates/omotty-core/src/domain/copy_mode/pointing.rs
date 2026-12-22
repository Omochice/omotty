//! What the pointer does in copy mode.

use super::{CopyMode, Selection, SelectionKind};
use crate::domain::screen_text::Position;

impl CopyMode {
    /// Has the screen show the text from `lines` further up, or further down when negative, stopping at the first and the last row.
    ///
    /// The cursor stays where it is in the text unless the screen leaves it behind, which takes it along at the edge, as Vim does.
    pub fn scroll(&mut self, lines: i32) {
        self.settle_search();
        let rows = usize::try_from(lines.unsigned_abs()).unwrap_or(usize::MAX);
        self.top = if lines > 0 {
            self.top.saturating_sub(rows)
        } else {
            let last = self.text.rows.len().saturating_sub(self.height);
            self.top.saturating_add(rows).min(last)
        };
        let bottom = self.top + self.height.saturating_sub(1);
        let row = self.cursor.row.clamp(self.top, bottom);
        if row != self.cursor.row {
            self.go_to_row(row);
        }
    }

    /// Selects the characters from the cell `from` of the screen to the cell `to`, both included, with the cursor at `to`.
    pub fn select(&mut self, from: Position, to: Position) {
        self.selection = Some(Selection {
            anchor: self.on_screen(from),
            kind: SelectionKind::Characters,
        });
        self.select_to(to);
    }

    /// Takes the cursor, and with it the end of the selection, to the cell `to` of the screen, telling whether it was not there before.
    pub fn select_to(&mut self, to: Position) -> bool {
        self.settle_search();
        let before = self.cursor;
        self.land(Some(self.on_screen(to)));
        self.cursor != before
    }

    /// The first cell in the text of the character at the cell `at` of the screen, or of the one nearest to it.
    fn on_screen(&self, at: Position) -> Position {
        let row = (self.top + at.row).min(self.text.rows.len().saturating_sub(1));
        self.lead(row, at.col.min(self.text.width(row).saturating_sub(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::SelectionKind;
    use super::*;
    use crate::domain::screen_text::RowSpan;
    use crate::domain::screen_text::tests::{at, hard, screen, soft};
    use crate::domain::text_search::{Direction, Pattern};

    /// Copy mode on the last three rows of ten, "0a" to "9a", with the cursor at the end of the middle one.
    fn on_the_last_rows() -> CopyMode {
        let rows: Vec<String> = (0..10).map(|row| format!("{row}a")).collect();
        let rows: Vec<_> = rows.iter().map(|row| hard(row)).collect();
        let history = screen(2, &rows);
        let mut shown = screen(2, &rows[7..]);
        shown.cursor = at(1, 1);
        let mut mode = CopyMode::new(shown);
        mode.widen(history, 0);
        mode
    }

    fn cursor_at(row: usize) -> RowSpan {
        RowSpan {
            row,
            first: 1,
            last: 1,
        }
    }

    #[test]
    fn the_pointer_puts_an_end_to_a_search_that_found_nothing() {
        let uses: [fn(&mut CopyMode); 2] = [
            |mode| mode.scroll(1),
            |mode| mode.select(at(0, 0), at(0, 1)),
        ];
        for uses_pointer in uses {
            let mut mode = on_the_last_rows();
            mode.search(Pattern::new("zz").unwrap(), Direction::Up);
            assert!(mode.misses());
            uses_pointer(&mut mode);
            assert!(!mode.misses());
        }
    }

    #[test]
    fn scrolling_leaves_the_cursor_on_its_row_until_that_goes_off_the_screen() {
        let mut mode = on_the_last_rows();
        mode.scroll(1);
        assert_eq!((mode.top(), mode.cursor()), (6, cursor_at(2)));
        mode.scroll(2);
        assert_eq!((mode.top(), mode.cursor()), (4, cursor_at(2)));
        mode.scroll(-1);
        assert_eq!((mode.top(), mode.cursor()), (5, cursor_at(1)));
        mode.scroll(-2);
        assert_eq!((mode.top(), mode.cursor()), (7, cursor_at(0)));
    }

    #[test]
    fn scrolling_stops_at_the_first_and_the_last_row() {
        let mut mode = on_the_last_rows();
        mode.scroll(-1);
        assert_eq!(mode.top(), 7);
        mode.scroll(i32::MAX);
        assert_eq!((mode.top(), mode.cursor()), (0, cursor_at(2)));
        mode.scroll(i32::MIN);
        assert_eq!(mode.top(), 7);
    }

    #[test]
    fn a_selection_grows_with_the_cursor_the_screen_takes_along() {
        let mut mode = on_the_last_rows();
        mode.toggle_selection(SelectionKind::Rows);
        mode.scroll(4);
        assert_eq!(mode.selected_text().as_deref(), Some("5a\n6a\n7a\n8a"));
    }

    #[test]
    fn dragging_selects_both_ends_whichever_comes_first() {
        let mut mode = CopyMode::new(screen(6, &[hard("abcdef"), hard("ghijkl")]));
        mode.select(at(0, 4), at(1, 1));
        assert_eq!(mode.selected_text().as_deref(), Some("ef\ngh"));
        assert!(mode.select_to(at(0, 2)));
        assert_eq!(mode.selected_text().as_deref(), Some("cde"));
        assert!(!mode.select_to(at(0, 2)));
    }

    #[test]
    fn either_cell_of_a_wide_character_takes_all_of_it() {
        let mut mode = CopyMode::new(screen(6, &[hard("a字字b")]));
        mode.select(at(0, 2), at(0, 3));
        assert_eq!(mode.selected_text().as_deref(), Some("字字"));
        assert_eq!((mode.cursor().first, mode.cursor().last), (3, 4));
    }

    #[test]
    fn a_row_broken_by_the_edge_comes_out_whole() {
        let mut mode = CopyMode::new(screen(3, &[hard("abc"), soft("def")]));
        mode.select(at(0, 1), at(1, 1));
        assert_eq!(mode.selected_text().as_deref(), Some("bcde"));
    }

    #[test]
    fn dragging_counts_the_rows_from_the_top_of_what_is_on_screen() {
        let mut mode = on_the_last_rows();
        mode.scroll(2);
        mode.select(at(0, 0), at(1, 9));
        assert_eq!(mode.selected_text().as_deref(), Some("5a\n6a"));
    }

    #[test]
    fn a_screen_without_rows_has_nowhere_to_scroll() {
        let mut mode = CopyMode::new(screen(0, &[]));
        mode.scroll(3);
        mode.scroll(-3);
        mode.select(at(0, 0), at(3, 3));
        assert_eq!(mode.top(), 0);
        assert_eq!(mode.selected_text().as_deref(), Some(""));
    }
}
