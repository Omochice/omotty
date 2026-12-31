//! Lines of text as the program wrote them, put back together from the rows they were broken into at the edge.

use std::ops::Range;

use crate::domain::screen_text::{Position, RowSpan, ScreenText, TextCell};

/// One line and the cells its characters are in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogicalLine {
    text: String,
    /// Where each character starts in the text, and the cell it is in, in order.
    cells: Vec<(usize, Position)>,
}

impl LogicalLine {
    /// The lines of `text` that have a row in `rows`, from the top, each in full.
    pub fn over(text: &ScreenText, rows: Range<usize>) -> impl Iterator<Item = Self> + '_ {
        let end = rows.end.min(text.rows.len());
        let end = end.checked_sub(1).map_or(0, |last| line_end(text, last));
        Self::parts(text, line_start(text, rows.start)..end)
    }

    /// The lines of `text` in `rows`, from the top, without what they have outside of these.
    pub fn parts(text: &ScreenText, rows: Range<usize>) -> impl Iterator<Item = Self> + '_ {
        let end = rows.end.min(text.rows.len());
        let mut next = rows.start;
        std::iter::from_fn(move || {
            (next < end).then(|| {
                let rows = next..line_end(text, next).min(end);
                next = rows.end;
                Self::joined(text, rows)
            })
        })
    }

    /// The line `row` of `text` is a part of and those above it, from the bottom, each in full.
    pub fn back_from(text: &ScreenText, row: usize) -> impl Iterator<Item = Self> + '_ {
        let mut next = (row < text.rows.len()).then_some(row);
        std::iter::from_fn(move || {
            let row = next?;
            let first = line_start(text, row);
            next = first.checked_sub(1);
            Some(Self::joined(text, first..line_end(text, row)))
        })
    }

    fn joined(text: &ScreenText, rows: Range<usize>) -> Self {
        let mut line = Self {
            text: String::new(),
            cells: Vec::new(),
        };
        for row in rows {
            for (col, cell) in text.rows[row].cells.iter().enumerate() {
                let character = match cell {
                    TextCell::Blank => " ",
                    TextCell::Char(character) => character,
                    TextCell::Spacer => continue,
                };
                line.cells.push((line.text.len(), Position { row, col }));
                line.text.push_str(character);
            }
        }
        line
    }

    /// The characters of the line.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The cells in `screen`, which the line was read from, that hold the characters in `bytes` of [`Self::text`], row by row.
    pub fn spans(&self, screen: &ScreenText, bytes: Range<usize>) -> Vec<RowSpan> {
        if bytes.is_empty() {
            return Vec::new();
        }
        // The cell the first byte is in may start before it, as a character and the marks on it share one.
        let from = self
            .cells
            .partition_point(|&(byte, _)| byte <= bytes.start)
            .saturating_sub(1);
        let to = self.cells.partition_point(|&(byte, _)| byte < bytes.end);
        let mut spans: Vec<RowSpan> = Vec::new();
        for &(_, at) in self.cells.get(from..to).unwrap_or_default() {
            let (_, last) = screen.char_span(at);
            match spans.last_mut() {
                Some(span) if span.row == at.row => span.last = last,
                _ => spans.push(RowSpan {
                    row: at.row,
                    first: at.col,
                    last,
                }),
            }
        }
        spans
    }
}

/// The first row of the line `row` is a part of.
fn line_start(text: &ScreenText, mut row: usize) -> usize {
    while row > 0 && text.runs_on(row - 1) {
        row -= 1;
    }
    row
}

/// The row after the last one of the line `row` is a part of.
fn line_end(text: &ScreenText, mut row: usize) -> usize {
    while text.runs_on(row) {
        row += 1;
    }
    row + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::screen_text::TextRow;
    use crate::domain::screen_text::tests::{hard, screen, soft};

    fn texts(screen: &ScreenText, rows: Range<usize>) -> Vec<String> {
        LogicalLine::over(screen, rows)
            .map(|line| line.text().to_owned())
            .collect()
    }

    fn span(row: usize, first: usize, last: usize) -> RowSpan {
        RowSpan { row, first, last }
    }

    #[test]
    fn rows_broken_at_the_edge_read_as_one_line() {
        let screen = screen(3, &[hard("abc"), soft("de"), hard("f"), hard("")]);
        assert_eq!(texts(&screen, 0..4), ["abcde", "f", ""]);
    }

    #[test]
    fn a_line_with_a_row_asked_for_is_read_in_full() {
        let screen = screen(
            2,
            &[hard("ab"), soft("cd"), soft("ef"), hard("gh"), soft("i")],
        );
        assert_eq!(texts(&screen, 1..2), ["abcdef"]);
        assert_eq!(texts(&screen, 2..4), ["abcdef", "ghi"]);
        assert_eq!(texts(&screen, 9..12), [""; 0]);
    }

    #[test]
    fn a_part_of_a_line_is_read_without_the_rows_not_asked_for() {
        let screen = screen(
            2,
            &[hard("ab"), soft("cd"), soft("ef"), hard("gh"), soft("i")],
        );
        let parts: Vec<_> = LogicalLine::parts(&screen, 1..4).collect();
        assert_eq!(
            parts.iter().map(LogicalLine::text).collect::<Vec<_>>(),
            ["cdef", "gh"]
        );
        assert_eq!(parts[1].spans(&screen, 0..2), [span(3, 0, 1)]);
        assert_eq!(LogicalLine::parts(&screen, 9..12).count(), 0);
    }

    #[test]
    fn lines_are_read_from_the_bottom_too_each_in_full() {
        let screen = screen(
            2,
            &[hard("ab"), soft("cd"), hard(""), hard("gh"), soft("i")],
        );
        let back = |row| -> Vec<String> {
            LogicalLine::back_from(&screen, row)
                .map(|line| line.text().to_owned())
                .collect()
        };
        assert_eq!(back(3), ["ghi", "", "abcd"]);
        assert_eq!(back(0), ["abcd"]);
        assert_eq!(back(9), [""; 0]);
    }

    #[test]
    fn the_cell_a_wide_character_did_not_fit_in_is_not_a_part_of_the_line() {
        let screen = screen(4, &[hard("abc"), soft("字d")]);
        assert_eq!(texts(&screen, 0..2), ["abc字d"]);
    }

    #[test]
    fn spans_are_the_cells_of_the_characters_row_by_row() {
        let screen = screen(4, &[hard("a字b"), soft("cd")]);
        let line = LogicalLine::over(&screen, 0..1).next().unwrap();
        let bytes = |text: &str| {
            let start = line.text().find(text).unwrap();
            start..start + text.len()
        };
        assert_eq!(line.spans(&screen, bytes("字")), [span(0, 1, 2)]);
        assert_eq!(
            line.spans(&screen, bytes("字bcd")),
            [span(0, 1, 3), span(1, 0, 1)]
        );
        assert_eq!(line.spans(&screen, 1..1), []);
    }

    #[test]
    fn a_character_from_the_middle_of_a_cell_is_in_that_cell() {
        let screen = ScreenText {
            cols: 2,
            rows: vec![TextRow {
                cells: vec![
                    TextCell::Char("e\u{301}".to_owned()),
                    TextCell::Char("x".to_owned()),
                ],
                continued: false,
            }],
            cursor: Position::default(),
        };
        let line = LogicalLine::over(&screen, 0..1).next().unwrap();
        assert_eq!(line.spans(&screen, 1..3), [span(0, 0, 0)]);
        assert_eq!(line.spans(&screen, 1..4), [span(0, 0, 1)]);
        assert_eq!(line.spans(&screen, 3..4), [span(0, 1, 1)]);
        assert_eq!(line.spans(&screen, 4..4), []);
    }
}
