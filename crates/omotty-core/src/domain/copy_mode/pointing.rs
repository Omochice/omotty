//! What the pointer does in copy mode.

use super::{CopyMode, Selection, SelectionKind, Stop};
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

    /// Selects the word at the cell `at` of the screen, or the blanks there, with the cursor at its end.
    ///
    /// Words are what `w` and `e` take for them, so one the edge broke is selected on both rows.
    pub fn select_word_at(&mut self, at: Position) {
        self.settle_search();
        self.cursor = self.on_screen(at);
        let class = self.class(Stop::Char(self.cursor));
        let char_alike = |stop| match stop {
            Stop::Char(at) if self.class(stop) == class => Some(at),
            _ => None,
        };
        let first = self.stops_before().map_while(char_alike).last();
        let last = self.stops_after().map_while(char_alike).last();
        self.selection = Some(Selection {
            anchor: first.unwrap_or(self.cursor),
            kind: SelectionKind::Characters,
        });
        self.land(Some(last.unwrap_or(self.cursor)));
        // The word may go on below the screen, and the cursor is always on it.
        self.keep_cursor_on_screen();
    }

    /// Selects the row at the cell `at` of the screen.
    pub fn select_row_at(&mut self, at: Position) {
        self.select(at, at);
        if let Some(selection) = &mut self.selection {
            selection.kind = SelectionKind::Rows;
        }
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
    use super::super::{Motion, SearchStart, SelectionKind};
    use super::*;
    use crate::domain::screen_text::tests::{at, hard, screen, soft};
    use crate::domain::screen_text::{RowSpan, ScreenText};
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
        let uses: [fn(&mut CopyMode); 3] = [
            |mode| mode.scroll(1),
            |mode| mode.select(at(0, 0), at(0, 1)),
            |mode| mode.select_word_at(at(0, 0)),
        ];
        for uses_pointer in uses {
            let mut mode = on_the_last_rows();
            mode.search(
                SearchStart::Cursor,
                Pattern::new("zz").unwrap(),
                Direction::Up,
            );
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

    /// The text of the word at the cell `cell` of `text`.
    fn word_at(text: &ScreenText, cell: Position) -> String {
        let mut mode = CopyMode::new(text.clone());
        mode.select_word_at(cell);
        mode.selected_text().unwrap()
    }

    #[test]
    fn a_word_is_selected_from_any_of_its_characters() {
        let text = screen(20, &[hard("ab foo_1.rs  字句x")]);
        for (col, word) in [
            (0, "ab"),
            (3, "foo_1"),
            (7, "foo_1"),
            (8, "."),
            (10, "rs"),
            (13, "字句"),
            (16, "字句"),
            (17, "x"),
        ] {
            assert_eq!(word_at(&text, at(0, col)), word, "{col}");
        }
    }

    #[test]
    fn a_word_broken_by_the_edge_is_selected_on_both_rows_and_no_word_goes_past_a_line_break() {
        let text = screen(5, &[hard("a bcd"), soft("ef"), hard("gh")]);
        assert_eq!(word_at(&text, at(0, 3)), "bcdef");
        assert_eq!(word_at(&text, at(1, 0)), "bcdef");
        assert_eq!(word_at(&text, at(2, 1)), "gh");
    }

    #[test]
    fn a_double_click_beside_the_text_selects_that_cell_alone() {
        let mut mode = CopyMode::new(screen(5, &[hard("ab")]));
        mode.select_word_at(at(0, 4));
        let cell = RowSpan {
            row: 0,
            first: 4,
            last: 4,
        };
        assert_eq!(mode.selection(), [cell]);
    }

    #[test]
    fn a_word_going_on_below_the_screen_takes_the_screen_along() {
        let rows = [hard("x"), hard("abc"), soft("def")];
        let mut mode = CopyMode::new(screen(3, &rows[..2]));
        mode.widen(screen(3, &rows), 1);
        mode.select_word_at(at(1, 0));
        assert_eq!(mode.selected_text().as_deref(), Some("abcdef"));
        assert_eq!((mode.top(), mode.cursor().row), (1, 1));
    }

    #[test]
    fn a_row_is_selected_whole_from_any_of_its_cells() {
        let mut mode = CopyMode::new(screen(5, &[hard("a b"), hard("c")]));
        mode.select_row_at(at(0, 4));
        assert_eq!(mode.selected_text().as_deref(), Some("a b"));
        mode.go(Motion::Down);
        assert_eq!(mode.selected_text().as_deref(), Some("a b\nc"));
    }

    #[test]
    fn a_screen_without_rows_has_nowhere_to_scroll() {
        let mut mode = CopyMode::new(screen(0, &[]));
        mode.scroll(3);
        mode.scroll(-3);
        mode.select_word_at(at(1, 1));
        mode.select(at(0, 0), at(3, 3));
        assert_eq!(mode.top(), 0);
        assert_eq!(mode.selected_text().as_deref(), Some(""));
    }
}
