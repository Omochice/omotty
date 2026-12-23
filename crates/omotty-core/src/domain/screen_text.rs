//! The text of a terminal's screen as it stood at one moment, cell by cell.

/// A cell of a [`ScreenText`], counted from its first row and its left edge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    /// The row, from the top.
    pub row: usize,
    /// The column, from the left.
    pub col: usize,
}

/// Columns `first` to `last` of one row, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowSpan {
    /// The row, from the top of the screen.
    pub row: usize,
    /// The leftmost column.
    pub first: usize,
    /// The rightmost column.
    pub last: usize,
}

/// What one cell holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextCell {
    /// Nothing was ever written here: it reads as a space, but not where the row runs on into the next.
    Blank,
    /// A character with the marks combined with it; a wide one is followed by a [`Self::Spacer`].
    Char(String),
    /// A cell that a character to its left reaches over.
    Spacer,
}

impl TextCell {
    fn is_space(&self) -> bool {
        match self {
            Self::Blank => true,
            Self::Char(text) => text == " ",
            Self::Spacer => false,
        }
    }
}

/// One row of cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRow {
    /// The cells from the left edge to the last one written to, as whatever is right of that is blank.
    pub cells: Vec<TextCell>,
    /// Whether the row goes on from the row above because the text ran past the edge, rather than starting after a line break.
    pub continued: bool,
}

impl TextRow {
    /// Whether the row reads as `other` does, whichever of their spaces were written and whichever only passed over.
    // A tab passes over cells, and a daemon that is asked for the row again answers with spaces in their place.
    pub fn reads_as(&self, other: &Self) -> bool {
        let (here, there) = (self.text(), other.text());
        here.len() == there.len()
            && here
                .iter()
                .zip(there)
                .all(|(here, there)| here == there || (here.is_space() && there.is_space()))
    }

    fn text(&self) -> &[TextCell] {
        let end = self.cells.iter().rposition(|cell| !cell.is_space());
        &self.cells[..end.map_or(0, |last| last + 1)]
    }
}

/// The cells of a screen and where the cursor was among them.
// Only the cells written to are kept, as thousands of rows are read at a time and most end long before the edge.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenText {
    /// How many cells wide every row is.
    pub cols: usize,
    /// The rows from the top.
    pub rows: Vec<TextRow>,
    /// Where the terminal's cursor was.
    pub cursor: Position,
}

impl ScreenText {
    /// The cell at `at`, or `None` outside the text.
    pub fn cell(&self, at: Position) -> Option<&TextCell> {
        let row = self.rows.get(at.row)?;
        (at.col < self.cols).then(|| row.cells.get(at.col).unwrap_or(&TextCell::Blank))
    }

    /// How many cells wide `row` is, or 0 for a row outside the text.
    pub fn width(&self, row: usize) -> usize {
        if row < self.rows.len() { self.cols } else { 0 }
    }

    /// Whether `row` goes on into the row below it without a line break.
    pub fn runs_on(&self, row: usize) -> bool {
        self.rows.get(row + 1).is_some_and(|next| next.continued)
    }

    /// The first and last column of the character covering `at`: a wide character's own cell and the spacers after it, reached from any of them.
    pub fn char_span(&self, at: Position) -> (usize, usize) {
        let spacer = |col| matches!(self.cell(Position { col, ..at }), Some(TextCell::Spacer));
        let mut first = at.col;
        while first > 0 && spacer(first) {
            first -= 1;
        }
        let mut last = at.col;
        while spacer(last + 1) {
            last += 1;
        }
        (first, last)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The cells holding `text`, where a character wider than one column also takes a spacer and a space is a space that was written.
    fn cells(text: &str) -> Vec<TextCell> {
        let mut cells = Vec::new();
        for character in text.chars() {
            cells.push(TextCell::Char(character.to_string()));
            if is_wide(character) {
                cells.push(TextCell::Spacer);
            }
        }
        cells
    }

    /// Whether `character` takes two columns, close enough for the text the tests use.
    fn is_wide(character: char) -> bool {
        ('\u{3000}'..='\u{9fff}').contains(&character)
            || ('\u{ff01}'..='\u{ff60}').contains(&character)
    }

    /// A row of the text written in [`screen`], which follows a line break.
    pub(crate) fn hard(text: &str) -> (&str, bool) {
        (text, false)
    }

    /// A row of the text written in [`screen`], which the row above ran on into.
    pub(crate) fn soft(text: &str) -> (&str, bool) {
        (text, true)
    }

    /// A screen `width` cells wide holding `rows`, with the cursor at its top-left cell.
    pub(crate) fn screen(width: usize, rows: &[(&str, bool)]) -> ScreenText {
        let rows: Vec<TextRow> = rows
            .iter()
            .map(|&(text, continued)| TextRow {
                cells: cells(text),
                continued,
            })
            .collect();
        let longest = rows.iter().map(|row| row.cells.len()).max();
        ScreenText {
            cols: width.max(longest.unwrap_or(0)),
            rows,
            cursor: Position::default(),
        }
    }

    pub(crate) fn at(row: usize, col: usize) -> Position {
        Position { row, col }
    }

    #[test]
    fn a_wide_character_spans_its_cell_and_its_spacer_from_either() {
        let text = screen(6, &[hard("a字b")]);
        assert_eq!(text.char_span(at(0, 1)), (1, 2));
        assert_eq!(text.char_span(at(0, 2)), (1, 2));
        assert_eq!(text.char_span(at(0, 0)), (0, 0));
        assert_eq!(text.char_span(at(0, 3)), (3, 3));
    }

    #[test]
    fn a_cell_outside_the_text_is_its_own_span() {
        let text = screen(2, &[hard("ab")]);
        assert_eq!(text.char_span(at(5, 7)), (7, 7));
        assert_eq!(text.cell(at(0, 2)), None);
        assert_eq!(text.cell(at(1, 0)), None);
        assert_eq!(text.width(1), 0);
    }

    #[test]
    fn a_cell_right_of_the_text_is_blank() {
        let text = screen(4, &[hard("ab")]);
        assert_eq!(text.cell(at(0, 3)), Some(&TextCell::Blank));
        assert_eq!(text.width(0), 4);
    }

    #[test]
    fn rows_read_the_same_whatever_spaces_end_them() {
        let text = screen(6, &[hard("a b"), hard("a b  "), hard("a  b"), hard("")]);
        assert!(text.rows[0].reads_as(&text.rows[1]));
        assert!(!text.rows[0].reads_as(&text.rows[2]));
        assert!(text.rows[3].reads_as(&TextRow {
            cells: Vec::new(),
            continued: true
        }));
    }

    #[test]
    fn cells_a_tab_passed_over_read_as_the_spaces_they_are_sent_again_as() {
        let mut passed_over = screen(6, &[hard("a  b")]).rows.remove(0);
        passed_over.cells[1] = TextCell::Blank;
        passed_over.cells[2] = TextCell::Blank;
        let sent_again = &screen(6, &[hard("a  b")]).rows[0];
        assert!(passed_over.reads_as(sent_again));
        assert!(!passed_over.reads_as(&screen(6, &[hard("a-b")]).rows[0]));
        assert!(!passed_over.reads_as(&screen(6, &[hard("a  c")]).rows[0]));
    }

    #[test]
    fn a_row_runs_on_only_into_a_row_that_continues_it() {
        let text = screen(3, &[hard("abc"), soft("de"), hard("f")]);
        assert!(text.runs_on(0));
        assert!(!text.runs_on(1));
        assert!(!text.runs_on(2));
    }
}
