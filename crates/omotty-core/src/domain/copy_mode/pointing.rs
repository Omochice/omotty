//! What the pointer does in copy mode.

use super::CopyMode;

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
}

#[cfg(test)]
mod tests {
    use super::super::SelectionKind;
    use super::*;
    use crate::domain::screen_text::RowSpan;
    use crate::domain::screen_text::tests::{at, hard, screen};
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
    fn scrolling_puts_an_end_to_a_search_that_found_nothing() {
        let mut mode = on_the_last_rows();
        mode.search(Pattern::new("zz").unwrap(), Direction::Up);
        assert!(mode.misses());
        mode.scroll(1);
        assert!(!mode.misses());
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
    fn a_screen_without_rows_has_nowhere_to_scroll() {
        let mut mode = CopyMode::new(screen(0, &[]));
        mode.scroll(3);
        mode.scroll(-3);
        assert_eq!(mode.top(), 0);
    }
}
