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
        .map(|col| text_cell(screen, row, col))
        .collect();
    let written = cells.iter().rposition(|cell| *cell != TextCell::Blank);
    cells.truncate(written.map_or(0, |last| last + 1));
    // Given back, as most rows are far shorter than the screen is wide.
    cells.shrink_to_fit();
    cells
}

fn text_cell(screen: &ScreenBuffer, row: u16, col: u16) -> TextCell {
    let Some(cell) = screen.cell(row, col) else {
        return TextCell::Blank;
    };
    match cell.grapheme {
        Grapheme::Empty => TextCell::Blank,
        Grapheme::Ascii(byte) => TextCell::Char(char::from(byte).to_string()),
        Grapheme::Char(character) => TextCell::Char(character.to_string()),
        Grapheme::Cluster(id) => {
            TextCell::Char(screen.cluster_str(id).unwrap_or_default().to_owned())
        }
        Grapheme::Spacer => TextCell::Spacer,
        // An OSC 66 sized character's other cells too, as the cursor should no more rest on them than on a wide character's second half.
        Grapheme::SizedSpacer if is_reached_from_the_left(screen, row, col) => TextCell::Spacer,
        // Not led back to the character in a row above, as a selection goes by rows and would hold the character once for every row it is tall.
        // More would not last in copy mode anyway, as the daemon sends the history that soon takes the place of the screen without any sizing.
        Grapheme::SizedSpacer => TextCell::Blank,
    }
}

/// Whether the sized character that takes up the cell starts on `row` rather than above it.
fn is_reached_from_the_left(screen: &ScreenBuffer, row: u16, col: u16) -> bool {
    // By value, as the daemon's client gives every cell a handle of its own.
    let sizing = screen.cell_sizing(row, col);
    (0..col)
        .rev()
        .take_while(|&col| screen.cell_sizing(row, col) == sizing)
        .filter_map(|col| screen.cell(row, col))
        .any(|cell| !matches!(cell.grapheme, Grapheme::Spacer | Grapheme::SizedSpacer))
}

#[cfg(test)]
pub(crate) mod tests {
    use felis_client_core::ShadowScreen;
    use felis_grid::{Cell, Grid, RowEncode, encode_row};
    use felis_protocol::RowPayload;
    use felis_protocol::messages::GridMsg;
    use omotty_core::domain::screen_text::{Position, TextCell, TextRow};

    use super::*;

    pub(crate) fn grid_with(rows: u16, cols: u16, bytes: &[u8]) -> Grid {
        let mut grid = Grid::new(rows, cols);
        felis_vt::Parser::new().advance(&mut grid, bytes);
        grid
    }

    /// The rows of `grid` as the daemon passes them on to a client.
    pub(crate) fn row_delta(grid: &Grid) -> GridMsg {
        let screen = grid.screen();
        let rows = (0..screen.rows())
            .map(|row| {
                let cells: Vec<Cell> = (0..screen.cols())
                    .filter_map(|col| screen.cell(row, col).copied())
                    .collect();
                let encoded = encode_row(
                    RowEncode {
                        cells: &cells,
                        pad_to: cells.len(),
                        sized_cells: &screen.row_sized_cells(row),
                        soft_wrap_continued: false,
                    },
                    screen.style_table(),
                );
                (row, RowPayload(encoded.unwrap()))
            })
            .collect();
        GridMsg::RowDelta { rows }
    }

    /// The screen of a client that `grid` was passed on to.
    pub(crate) fn mirrored(grid: &Grid) -> ShadowScreen {
        let screen = grid.screen();
        let mut mirror = ShadowScreen::new(screen.rows(), screen.cols());
        mirror.apply(&row_delta(grid)).unwrap();
        mirror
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
    fn a_scaled_character_reaches_over_the_cells_of_its_own_row_alone() {
        let grid = grid_with(3, 6, b"\r\na\x1b[1;2H\x1b]66;s=2;XY\x07");
        let text = screen_text(mirrored(&grid).screen());
        assert_eq!(
            text.rows[0].cells,
            vec![
                TextCell::Blank,
                char("X"),
                TextCell::Spacer,
                char("Y"),
                TextCell::Spacer
            ]
        );
        assert_eq!(text.rows[1].cells, vec![char("a")]);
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
