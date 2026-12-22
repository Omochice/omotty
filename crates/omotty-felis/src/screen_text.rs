//! The text of a felis screen in the terms the app reads it in.

use felis_grid::{Grapheme, ScreenBuffer};
use omotty_core::domain::screen_text::{Position, ScreenText, TextCell, TextRow};

/// The cells of `screen` as they are now, and where its cursor is.
pub fn screen_text(screen: &ScreenBuffer) -> ScreenText {
    let rows = (0..screen.rows())
        .map(|row| TextRow {
            cells: written_cells(screen, row),
            continued: screen.row_soft_wrap_continued(row),
        })
        .collect();
    let cursor = screen.cursor();
    ScreenText {
        cols: usize::from(screen.cols()),
        rows,
        cursor: Position {
            row: usize::from(cursor.row),
            col: usize::from(cursor.col),
        },
    }
}

fn written_cells(screen: &ScreenBuffer, row: u16) -> Vec<TextCell> {
    let mut cells: Vec<TextCell> = (0..screen.cols())
        .map(|col| {
            screen
                .cell(row, col)
                .map_or(TextCell::Blank, |cell| text_cell(screen, cell.grapheme))
        })
        .collect();
    let written = cells.iter().rposition(|cell| *cell != TextCell::Blank);
    cells.truncate(written.map_or(0, |last| last + 1));
    // Given back, as most rows are far shorter than the screen is wide.
    cells.shrink_to_fit();
    cells
}

fn text_cell(screen: &ScreenBuffer, grapheme: Grapheme) -> TextCell {
    match grapheme {
        Grapheme::Empty => TextCell::Blank,
        Grapheme::Ascii(byte) => TextCell::Char(char::from(byte).to_string()),
        Grapheme::Char(character) => TextCell::Char(character.to_string()),
        Grapheme::Cluster(id) => {
            TextCell::Char(screen.cluster_str(id).unwrap_or_default().to_owned())
        }
        // An OSC 66 sized character's other cells too, as the cursor should no more rest on them than on a wide character's second half.
        Grapheme::Spacer | Grapheme::SizedSpacer => TextCell::Spacer,
    }
}

#[cfg(test)]
mod tests {
    use felis_grid::Grid;
    use omotty_core::domain::screen_text::{Position, TextCell, TextRow};

    use super::*;

    fn grid_with(rows: u16, cols: u16, bytes: &[u8]) -> Grid {
        let mut grid = Grid::new(rows, cols);
        felis_vt::Parser::new().advance(&mut grid, bytes);
        grid
    }

    fn char(text: &str) -> TextCell {
        TextCell::Char(text.to_owned())
    }

    #[test]
    fn the_cells_up_to_the_last_one_written_hold_their_text() {
        let grid = grid_with(2, 4, b"a b\r\nc");
        let text = screen_text(grid.screen());
        assert_eq!(
            text.rows,
            vec![
                TextRow {
                    cells: vec![char("a"), char(" "), char("b")],
                    continued: false,
                },
                TextRow {
                    cells: vec![char("c")],
                    continued: false,
                },
            ]
        );
        assert_eq!(text.cols, 4);
        assert_eq!(text.cursor, Position { row: 1, col: 1 });
    }

    #[test]
    fn a_wide_character_is_followed_by_a_spacer() {
        let grid = grid_with(1, 4, "字b".as_bytes());
        let text = screen_text(grid.screen());
        assert_eq!(
            text.rows[0].cells,
            vec![char("字"), TextCell::Spacer, char("b")]
        );
    }

    #[test]
    fn a_combining_mark_stays_with_its_character() {
        let grid = grid_with(1, 3, "e\u{301}x".as_bytes());
        let text = screen_text(grid.screen());
        assert_eq!(text.rows[0].cells[0], char("e\u{301}"));
        assert_eq!(text.rows[0].cells[1], char("x"));
    }

    #[test]
    fn a_row_the_text_ran_on_into_is_marked_continued() {
        let grid = grid_with(3, 3, b"abcdef\r\ng");
        let text = screen_text(grid.screen());
        let continued: Vec<bool> = text.rows.iter().map(|row| row.continued).collect();
        assert_eq!(continued, vec![false, true, false]);
    }
}
