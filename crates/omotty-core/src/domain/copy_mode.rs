//! A cursor moved over the text of a terminal's screen by Vim's motions, selecting text to copy.

use crate::domain::screen_text::{Position, ScreenText, TextCell};

/// A move of the cursor, named after the Vim key that makes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// One character left, as `h` moves.
    Left,
    /// One row down, as `j` moves.
    Down,
    /// One row up, as `k` moves.
    Up,
    /// One character right, as `l` moves.
    Right,
    /// To the first column of the row, as `0` moves.
    RowStart,
    /// To the last character of the row that is not blank, as `$` moves.
    RowEnd,
    /// To the start of the next word, as `w` moves.
    NextWord,
    /// To the start of this word or the one before, as `b` moves.
    PreviousWord,
    /// To the end of this word or the next, as `e` moves.
    WordEnd,
    /// Half the screen's rows down, as Ctrl+D moves.
    HalfScreenDown,
    /// Half the screen's rows up, as Ctrl+U moves.
    HalfScreenUp,
}

/// How a selection grows from where it started to the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionKind {
    /// Character by character, as `v` selects.
    Characters,
    /// Whole rows, as `V` selects.
    Rows,
}

/// Columns `first` to `last` of one row, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowSpan {
    /// The row.
    pub row: usize,
    /// The leftmost column.
    pub first: usize,
    /// The rightmost column.
    pub last: usize,
}

/// The cursor and the selection over a terminal's text held still.
#[derive(Debug)]
pub struct CopyMode {
    text: ScreenText,
    /// Always the first cell of a character, never a spacer.
    cursor: Position,
    want: Want,
    selection: Option<Selection>,
}

/// The column `j` and `k` aim for, which a row too short or a wide character in the way does not change, as Vim keeps it.
#[derive(Debug, Clone, Copy)]
enum Want {
    Column(usize),
    /// The last character that is not blank, as after `$`.
    RowEnd,
}

#[derive(Debug, Clone, Copy)]
struct Selection {
    anchor: Position,
    kind: SelectionKind,
}

/// What Vim tells words apart by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Blank,
    /// Letters, digits and underscores.
    Word,
    /// Anything else that is not blank.
    Punctuation,
}

/// A place a word motion passes on its way through the text, in reading order.
#[derive(Debug, Clone, Copy)]
enum Stop {
    /// The character starting at this cell.
    Char(Position),
    /// A line with nothing written on it, where the cursor rests on the first column as Vim's rests on an empty line.
    EmptyLine(usize),
    /// The break after the last row of a line, which separates words as a blank does.
    LineEnd(usize),
}

impl Stop {
    /// Where the stop falls among the cells, the break after a row coming after all of them.
    fn order(self) -> (usize, usize) {
        match self {
            Self::Char(at) => (at.row, at.col),
            Self::EmptyLine(row) => (row, 0),
            Self::LineEnd(row) => (row, usize::MAX),
        }
    }

    /// Where the cursor rests on the stop, or `None` for a stop it cannot rest on.
    fn landing(self) -> Option<Position> {
        match self {
            Self::Char(at) => Some(at),
            Self::EmptyLine(row) => Some(Position { row, col: 0 }),
            Self::LineEnd(_) => None,
        }
    }
}

impl CopyMode {
    /// Starts at the character under the terminal's cursor.
    pub fn new(text: ScreenText) -> Self {
        let row = text.cursor.row.min(text.rows.len().saturating_sub(1));
        let col = text.cursor.col.min(text.width(row).saturating_sub(1));
        let (col, _) = text.char_span(Position { row, col });
        Self {
            text,
            cursor: Position { row, col },
            want: Want::Column(col),
            selection: None,
        }
    }

    /// The cells of the character under the cursor.
    pub fn cursor(&self) -> RowSpan {
        let (first, last) = self.text.char_span(self.cursor);
        RowSpan {
            row: self.cursor.row,
            first,
            last,
        }
    }

    /// Moves the cursor, staying put where the text gives it nowhere to go.
    pub fn go(&mut self, motion: Motion) {
        let Position { row, col } = self.cursor;
        match motion {
            Motion::Left if col > 0 => self.land(Some(self.lead(row, col - 1))),
            Motion::Right => {
                let (_, last) = self.text.char_span(self.cursor);
                if last + 1 < self.text.width(row) {
                    self.land(Some(self.lead(row, last + 1)));
                }
            }
            Motion::Left => {}
            Motion::Down if row + 1 < self.text.rows.len() => self.go_to_row(row + 1),
            Motion::Up if row > 0 => self.go_to_row(row - 1),
            Motion::Down | Motion::Up => {}
            Motion::RowStart => self.land(Some(self.lead(row, 0))),
            Motion::RowEnd => {
                self.cursor.col = self.row_end(row);
                self.want = Want::RowEnd;
            }
            Motion::NextWord => self.land(self.next_word()),
            Motion::PreviousWord => self.land(self.previous_word()),
            Motion::WordEnd => self.land(self.word_end()),
            Motion::HalfScreenDown => {
                let last = self.text.rows.len().saturating_sub(1);
                self.go_to_row((row + self.half_screen()).min(last));
            }
            Motion::HalfScreenUp => self.go_to_row(row.saturating_sub(self.half_screen())),
        }
    }

    /// Starts selecting `kind`-wise from the cursor, stops selecting when a `kind` selection is under way, or makes the one under way `kind`.
    pub fn toggle_selection(&mut self, kind: SelectionKind) {
        self.selection = match self.selection {
            Some(selection) if selection.kind == kind => None,
            Some(selection) => Some(Selection { kind, ..selection }),
            None => Some(Selection {
                anchor: self.cursor,
                kind,
            }),
        };
    }

    /// The cells selected, row by row from the top.
    pub fn selection(&self) -> Vec<RowSpan> {
        let Some(selection) = self.selection else {
            return Vec::new();
        };
        let start = selection.anchor.min(self.cursor);
        let end = selection.anchor.max(self.cursor);
        let (_, end_last) = self.text.char_span(end);
        (start.row..=end.row)
            .map(|row| {
                let row_last = self.text.width(row).saturating_sub(1);
                let (first, last) = match selection.kind {
                    SelectionKind::Rows => (0, row_last),
                    SelectionKind::Characters => (
                        if row == start.row { start.col } else { 0 },
                        if row == end.row { end_last } else { row_last },
                    ),
                };
                RowSpan { row, first, last }
            })
            .collect()
    }

    /// The text selected, or `None` when nothing is.
    ///
    /// Rows join with a line break, and lose the blanks at their end, unless the row ran on into the next one.
    pub fn selected_text(&self) -> Option<String> {
        self.selection?;
        let spans = self.selection();
        let mut out = String::new();
        for (index, span) in spans.iter().enumerate() {
            let mut line = String::new();
            // Only cells something was written to, so that a printed space at the edge of a row running on survives while the never-written cells a wide character left there do not.
            let mut written = 0;
            for col in span.first..=span.last {
                match self.text.cell(Position { row: span.row, col }) {
                    Some(TextCell::Blank) => line.push(' '),
                    Some(TextCell::Char(text)) => {
                        line.push_str(text);
                        written = line.len();
                    }
                    Some(TextCell::Spacer) | None => {}
                }
            }
            let last = index + 1 == spans.len();
            if !last && self.text.runs_on(span.row) {
                line.truncate(written);
                out.push_str(&line);
            } else {
                out.push_str(line.trim_end());
                if !last {
                    out.push('\n');
                }
            }
        }
        Some(out)
    }

    /// Puts the cursor on `at` and aims `j` and `k` at its column, or leaves it where it is for `None`.
    fn land(&mut self, at: Option<Position>) {
        if let Some(at) = at {
            self.cursor = at;
            self.want = Want::Column(at.col);
        }
    }

    /// Half the rows of the screen, and one row where the screen is too short to halve, so the keys still move.
    fn half_screen(&self) -> usize {
        (self.text.rows.len() / 2).max(1)
    }

    fn go_to_row(&mut self, row: usize) {
        let col = match self.want {
            Want::Column(col) => {
                self.lead(row, col.min(self.text.width(row).saturating_sub(1)))
                    .col
            }
            Want::RowEnd => self.row_end(row),
        };
        self.cursor = Position { row, col };
    }

    /// The first cell of the character covering `col` of `row`.
    fn lead(&self, row: usize, col: usize) -> Position {
        let (col, _) = self.text.char_span(Position { row, col });
        Position { row, col }
    }

    /// The first column of the last character of `row` that is not blank, or the row's first column when all of it is.
    fn row_end(&self, row: usize) -> usize {
        let last = self.text.rows.get(row).and_then(|cells| {
            cells
                .cells
                .iter()
                .rposition(|cell| class(Some(cell)) != Class::Blank)
        });
        self.lead(row, last.unwrap_or(0)).col
    }

    fn next_word(&self) -> Option<Position> {
        let start = class(self.text.cell(self.cursor));
        let mut stops = self.stops_after().peekable();
        let mut last = None;
        if start != Class::Blank {
            while let Some(stop) = stops.next_if(|&stop| self.class(stop) == start) {
                last = stop.landing().or(last);
            }
        }
        for stop in stops {
            if self.class(stop) != Class::Blank || matches!(stop, Stop::EmptyLine(_)) {
                return stop.landing();
            }
            last = stop.landing().or(last);
        }
        // As Vim's `w` ends on the last character when no word follows.
        last
    }

    fn previous_word(&self) -> Option<Position> {
        let mut stops = self.stops_before().peekable();
        let mut last = None;
        while let Some(stop) = stops.next_if(|&stop| self.class(stop) == Class::Blank) {
            if matches!(stop, Stop::EmptyLine(_)) {
                return stop.landing();
            }
            last = stop.landing().or(last);
        }
        if let Some(stop) = stops.next() {
            let word = self.class(stop);
            last = stop.landing();
            while let Some(stop) = stops.next_if(|&stop| self.class(stop) == word) {
                last = stop.landing();
            }
        }
        last
    }

    fn word_end(&self) -> Option<Position> {
        let start = class(self.text.cell(self.cursor));
        let mut stops = self.stops_after().peekable();
        let mut last = None;
        let in_word =
            start != Class::Blank && stops.peek().is_some_and(|&stop| self.class(stop) == start);
        if !in_word {
            while let Some(stop) = stops.next_if(|&stop| self.class(stop) == Class::Blank) {
                last = stop.landing().or(last);
            }
        }
        if let Some(stop) = stops.next() {
            let word = self.class(stop);
            last = stop.landing();
            while let Some(stop) = stops.next_if(|&stop| self.class(stop) == word) {
                last = stop.landing();
            }
        }
        last
    }

    fn class(&self, stop: Stop) -> Class {
        match stop {
            Stop::Char(at) => class(self.text.cell(at)),
            Stop::EmptyLine(_) | Stop::LineEnd(_) => Class::Blank,
        }
    }

    /// The stops after the cursor, in reading order.
    fn stops_after(&self) -> impl Iterator<Item = Stop> + '_ {
        let from = (self.cursor.row, self.cursor.col);
        (self.cursor.row..self.text.rows.len())
            .flat_map(|row| self.row_stops(row))
            .skip_while(move |stop| stop.order() <= from)
    }

    /// The stops before the cursor, nearest first.
    fn stops_before(&self) -> impl Iterator<Item = Stop> + '_ {
        let from = (self.cursor.row, self.cursor.col);
        (0..=self.cursor.row)
            .rev()
            .flat_map(|row| self.row_stops(row).into_iter().rev())
            .skip_while(move |stop| stop.order() >= from)
    }

    /// The stops of `row` from the left.
    ///
    /// The blanks after the last cell written to are left out, as they hold no text: a line's end then comes right after its text, as in Vim, and a word running on into the next row is not split by what a wide character left at the edge.
    fn row_stops(&self, row: usize) -> Vec<Stop> {
        let Some(cells) = self.text.rows.get(row) else {
            return Vec::new();
        };
        let end = cells
            .cells
            .iter()
            .rposition(|cell| *cell != TextCell::Blank)
            .map_or(0, |last| last + 1);
        let runs_on = self.text.runs_on(row);
        if end == 0 && !cells.continued && !runs_on {
            return vec![Stop::EmptyLine(row)];
        }
        let mut stops = Vec::new();
        let mut col = 0;
        while col < end {
            stops.push(Stop::Char(Position { row, col }));
            col = self.text.char_span(Position { row, col }).1 + 1;
        }
        if !runs_on {
            stops.push(Stop::LineEnd(row));
        }
        stops
    }
}

fn class(cell: Option<&TextCell>) -> Class {
    let Some(TextCell::Char(text)) = cell else {
        return Class::Blank;
    };
    match text.chars().next() {
        Some(c) if c == '_' || c.is_alphanumeric() => Class::Word,
        Some(c) if !c.is_whitespace() => Class::Punctuation,
        _ => Class::Blank,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::screen_text::tests::{at, hard, screen, soft};

    fn mode_at(text: ScreenText, cursor: Position) -> CopyMode {
        CopyMode::new(ScreenText { cursor, ..text })
    }

    fn span(row: usize, first: usize, last: usize) -> RowSpan {
        RowSpan { row, first, last }
    }

    /// Where the cursor is, as the row and the first column of its character.
    fn place(mode: &CopyMode) -> Position {
        let cursor = mode.cursor();
        at(cursor.row, cursor.first)
    }

    fn go(mode: &mut CopyMode, motions: &[Motion]) -> Position {
        for &motion in motions {
            mode.go(motion);
        }
        place(mode)
    }

    /// Where `motion` takes the cursor from each of `from`, in turn, on `text`.
    fn trail(text: &ScreenText, from: Position, motion: Motion, steps: usize) -> Vec<Position> {
        let mut mode = mode_at(text.clone(), from);
        (0..steps).map(|_| go(&mut mode, &[motion])).collect()
    }

    use Motion::*;

    #[test]
    fn the_cursor_starts_on_the_terminal_cursor() {
        let mode = mode_at(screen(4, &[hard("ab"), hard("cd")]), at(1, 1));
        assert_eq!(mode.cursor(), span(1, 1, 1));
    }

    #[test]
    fn a_cursor_starting_on_a_spacer_rests_on_its_wide_character() {
        let mode = mode_at(screen(6, &[hard("a字b")]), at(0, 2));
        assert_eq!(mode.cursor(), span(0, 1, 2));
    }

    #[test]
    fn a_cursor_starting_past_the_text_is_pulled_into_it() {
        let mode = mode_at(screen(3, &[hard("ab"), hard("cd")]), at(9, 9));
        assert_eq!(mode.cursor(), span(1, 2, 2));
    }

    #[test]
    fn a_screen_without_cells_holds_the_cursor_at_the_origin_and_has_nothing_to_copy() {
        let mut mode = CopyMode::new(ScreenText::default());
        for motion in [
            Left,
            Down,
            Up,
            Right,
            RowStart,
            RowEnd,
            NextWord,
            PreviousWord,
            WordEnd,
            HalfScreenDown,
            HalfScreenUp,
        ] {
            mode.go(motion);
        }
        mode.toggle_selection(SelectionKind::Characters);
        assert_eq!(mode.cursor(), span(0, 0, 0));
        assert_eq!(mode.selected_text().as_deref(), Some(""));
    }

    #[test]
    fn h_and_l_step_over_a_wide_character_as_one() {
        let text = screen(5, &[hard("a字b")]);
        assert_eq!(
            trail(&text, at(0, 0), Right, 3),
            vec![at(0, 1), at(0, 3), at(0, 4)]
        );
        assert_eq!(
            trail(&text, at(0, 4), Left, 3),
            vec![at(0, 3), at(0, 1), at(0, 0)]
        );
    }

    #[test]
    fn h_and_l_stop_at_the_edges_of_the_row_and_rest_on_blanks_past_the_text() {
        let text = screen(4, &[hard("ab"), hard("cd")]);
        assert_eq!(
            trail(&text, at(0, 0), Right, 4),
            vec![at(0, 1), at(0, 2), at(0, 3), at(0, 3)]
        );
        assert_eq!(trail(&text, at(1, 0), Left, 1), vec![at(1, 0)]);
    }

    #[test]
    fn j_and_k_keep_the_column_and_stop_at_the_first_and_last_rows() {
        let text = screen(3, &[hard("abc"), hard("def"), hard("ghi")]);
        assert_eq!(
            trail(&text, at(0, 2), Down, 3),
            vec![at(1, 2), at(2, 2), at(2, 2)]
        );
        assert_eq!(trail(&text, at(1, 1), Up, 2), vec![at(0, 1), at(0, 1)]);
    }

    #[test]
    fn d_and_u_go_half_the_screen_down_and_up_keeping_the_column_and_stop_at_the_last_and_first_rows()
     {
        let text = screen(
            3,
            &[
                hard("abc"),
                hard("d"),
                hard("ghi"),
                hard("jkl"),
                hard("mno"),
            ],
        );
        assert_eq!(
            trail(&text, at(0, 2), HalfScreenDown, 3),
            vec![at(2, 2), at(4, 2), at(4, 2)]
        );
        assert_eq!(
            trail(&text, at(3, 1), HalfScreenUp, 2),
            vec![at(1, 1), at(0, 1)]
        );
    }

    #[test]
    fn d_and_u_go_one_row_on_a_screen_too_short_to_halve() {
        let text = screen(1, &[hard("a")]);
        assert_eq!(trail(&text, at(0, 0), HalfScreenDown, 1), vec![at(0, 0)]);
        let text = screen(1, &[hard("a"), hard("b")]);
        assert_eq!(trail(&text, at(0, 0), HalfScreenDown, 1), vec![at(1, 0)]);
    }

    #[test]
    fn j_onto_a_wide_character_rests_on_it_and_the_column_comes_back_after_it() {
        let text = screen(4, &[hard("abcd"), hard("a字"), hard("abcd")]);
        assert_eq!(trail(&text, at(0, 2), Down, 2), vec![at(1, 1), at(2, 2)]);
    }

    #[test]
    fn zero_goes_to_the_first_column_and_dollar_to_the_last_character_that_is_not_blank() {
        let text = screen(8, &[hard("  ab c  ")]);
        let mut mode = mode_at(text, at(0, 3));
        assert_eq!(go(&mut mode, &[RowEnd]), at(0, 5));
        assert_eq!(go(&mut mode, &[RowStart]), at(0, 0));
    }

    #[test]
    fn dollar_rests_on_a_wide_character_ending_the_row() {
        let mut mode = mode_at(screen(6, &[hard("a字")]), at(0, 0));
        assert_eq!(mode.cursor(), span(0, 0, 0));
        mode.go(RowEnd);
        assert_eq!(mode.cursor(), span(0, 1, 2));
    }

    #[test]
    fn dollar_on_a_blank_row_goes_to_its_first_column() {
        let mut mode = mode_at(screen(4, &[hard("")]), at(0, 2));
        assert_eq!(go(&mut mode, &[RowEnd]), at(0, 0));
    }

    #[test]
    fn after_dollar_j_and_k_go_to_the_end_of_each_row() {
        let text = screen(6, &[hard("abcd"), hard("ab"), hard("abcde")]);
        let mut mode = mode_at(text, at(0, 0));
        assert_eq!(go(&mut mode, &[RowEnd, Down]), at(1, 1));
        assert_eq!(go(&mut mode, &[Down]), at(2, 4));
        assert_eq!(go(&mut mode, &[Left, Up]), at(1, 3));
    }

    #[test]
    fn w_goes_to_the_start_of_each_word_and_punctuation_is_a_word_of_its_own() {
        let text = screen(16, &[hard("foo_1 bar.baz  x")]);
        assert_eq!(
            trail(&text, at(0, 0), NextWord, 5),
            vec![at(0, 6), at(0, 9), at(0, 10), at(0, 15), at(0, 15)]
        );
    }

    #[test]
    fn w_goes_on_to_the_next_row_and_stops_on_an_empty_one() {
        let text = screen(5, &[hard("ab"), hard(" cd"), hard(""), hard("ef")]);
        assert_eq!(
            trail(&text, at(0, 0), NextWord, 3),
            vec![at(1, 1), at(2, 0), at(3, 0)]
        );
    }

    #[test]
    fn w_takes_a_word_running_on_into_the_next_row_as_one() {
        let text = screen(3, &[hard("abc"), soft("de "), hard("fg")]);
        assert_eq!(trail(&text, at(0, 0), NextWord, 1), vec![at(2, 0)]);
    }

    #[test]
    fn w_takes_a_word_across_the_blank_a_wide_character_left_at_the_edge_as_one() {
        let text = screen(4, &[hard("abc"), soft("字字"), hard("d")]);
        assert_eq!(trail(&text, at(0, 0), NextWord, 1), vec![at(2, 0)]);
    }

    #[test]
    fn w_takes_a_hard_row_end_as_a_break_between_words() {
        let text = screen(3, &[hard("abc"), hard("def")]);
        assert_eq!(trail(&text, at(0, 0), NextWord, 1), vec![at(1, 0)]);
    }

    #[test]
    fn w_on_the_last_word_goes_to_its_last_character() {
        let text = screen(8, &[hard("ab cd")]);
        assert_eq!(trail(&text, at(0, 3), NextWord, 1), vec![at(0, 4)]);
    }

    #[test]
    fn w_steps_over_japanese_text_by_whole_characters() {
        let text = screen(12, &[hard("日本語 です")]);
        assert_eq!(trail(&text, at(0, 0), NextWord, 1), vec![at(0, 7)]);
    }

    #[test]
    fn b_goes_back_to_the_start_of_this_word_and_then_the_one_before() {
        let text = screen(12, &[hard("foo bar.baz")]);
        assert_eq!(
            trail(&text, at(0, 9), PreviousWord, 5),
            vec![at(0, 8), at(0, 7), at(0, 4), at(0, 0), at(0, 0)]
        );
    }

    #[test]
    fn b_goes_back_over_rows_and_stops_on_an_empty_one() {
        let text = screen(5, &[hard("ab"), hard(""), hard("cd ef")]);
        assert_eq!(
            trail(&text, at(2, 3), PreviousWord, 3),
            vec![at(2, 0), at(1, 0), at(0, 0)]
        );
    }

    #[test]
    fn b_takes_a_word_running_on_from_the_row_above_as_one() {
        let text = screen(3, &[hard("x a"), soft("bcd")]);
        assert_eq!(trail(&text, at(1, 2), PreviousWord, 1), vec![at(0, 2)]);
    }

    #[test]
    fn e_goes_to_the_end_of_this_word_and_then_the_next() {
        let text = screen(12, &[hard("foo bar.baz")]);
        assert_eq!(
            trail(&text, at(0, 0), WordEnd, 5),
            vec![at(0, 2), at(0, 6), at(0, 7), at(0, 10), at(0, 10)]
        );
    }

    #[test]
    fn e_goes_on_over_empty_rows_to_the_end_of_the_next_word() {
        let text = screen(4, &[hard("ab"), hard(""), hard(" cd")]);
        assert_eq!(trail(&text, at(0, 1), WordEnd, 1), vec![at(2, 2)]);
    }

    #[test]
    fn e_ends_a_word_running_on_into_the_next_row_on_that_row() {
        let text = screen(3, &[hard("abc"), soft("de")]);
        assert_eq!(trail(&text, at(0, 0), WordEnd, 1), vec![at(1, 1)]);
    }

    #[test]
    fn nothing_is_selected_until_v_and_then_the_cells_from_where_it_was_pressed() {
        let text = screen(4, &[hard("abcd"), hard("efgh"), hard("ijkl")]);
        let mut mode = mode_at(text, at(0, 2));
        assert_eq!(mode.selection(), vec![]);
        assert_eq!(mode.selected_text(), None);
        mode.toggle_selection(SelectionKind::Characters);
        go(&mut mode, &[Down, Down, Left]);
        assert_eq!(
            mode.selection(),
            vec![span(0, 2, 3), span(1, 0, 3), span(2, 0, 1)]
        );
        assert_eq!(mode.selected_text().as_deref(), Some("cd\nefgh\nij"));
    }

    #[test]
    fn a_selection_made_backwards_covers_the_same_cells() {
        let text = screen(4, &[hard("abcd"), hard("efgh")]);
        let mut mode = mode_at(text, at(1, 1));
        mode.toggle_selection(SelectionKind::Characters);
        go(&mut mode, &[Up, Right]);
        assert_eq!(mode.selection(), vec![span(0, 2, 3), span(1, 0, 1)]);
        assert_eq!(mode.selected_text().as_deref(), Some("cd\nef"));
    }

    #[test]
    fn a_selection_ending_on_a_wide_character_takes_all_of_it() {
        let text = screen(6, &[hard("a字b")]);
        let mut mode = mode_at(text, at(0, 0));
        mode.toggle_selection(SelectionKind::Characters);
        mode.go(Right);
        assert_eq!(mode.selection(), vec![span(0, 0, 2)]);
        assert_eq!(mode.selected_text().as_deref(), Some("a字"));
    }

    #[test]
    fn copied_rows_lose_their_trailing_blanks_where_a_line_ends() {
        let text = screen(6, &[hard("ab"), hard("cd  ")]);
        let mut mode = mode_at(text, at(0, 0));
        mode.toggle_selection(SelectionKind::Characters);
        go(
            &mut mode,
            &[Down, RowStart, Right, Right, Right, Right, Right],
        );
        assert_eq!(mode.selected_text().as_deref(), Some("ab\ncd"));
    }

    #[test]
    fn copied_rows_that_ran_on_join_without_a_break_keeping_written_spaces() {
        let text = screen(3, &[hard("a b"), soft("c  "), soft("d"), hard("e")]);
        let mut mode = mode_at(text, at(0, 0));
        mode.toggle_selection(SelectionKind::Characters);
        go(&mut mode, &[Down, Down, Down]);
        assert_eq!(mode.selected_text().as_deref(), Some("a bc  d\ne"));
    }

    #[test]
    fn copied_rows_that_ran_on_drop_the_blank_a_wide_character_left_at_the_edge() {
        let text = screen(4, &[hard("abc"), soft("字")]);
        let mut mode = mode_at(text, at(0, 0));
        mode.toggle_selection(SelectionKind::Characters);
        go(&mut mode, &[Down]);
        assert_eq!(mode.selected_text().as_deref(), Some("abc字"));
    }

    #[test]
    fn a_row_selection_takes_whole_rows_without_a_final_line_break() {
        let text = screen(5, &[hard("ab"), hard("cdef"), hard("g")]);
        let mut mode = mode_at(text, at(1, 2));
        mode.toggle_selection(SelectionKind::Rows);
        assert_eq!(mode.selection(), vec![span(1, 0, 4)]);
        go(&mut mode, &[Up]);
        assert_eq!(mode.selection(), vec![span(0, 0, 4), span(1, 0, 4)]);
        assert_eq!(mode.selected_text().as_deref(), Some("ab\ncdef"));
    }

    #[test]
    fn pressing_the_key_of_the_selection_under_way_stops_selecting() {
        let mut mode = mode_at(screen(4, &[hard("abcd")]), at(0, 0));
        mode.toggle_selection(SelectionKind::Characters);
        mode.toggle_selection(SelectionKind::Characters);
        assert_eq!(mode.selected_text(), None);
        mode.toggle_selection(SelectionKind::Rows);
        mode.toggle_selection(SelectionKind::Rows);
        assert_eq!(mode.selected_text(), None);
    }

    #[test]
    fn pressing_the_key_of_the_other_kind_changes_the_selection_keeping_where_it_started() {
        let text = screen(4, &[hard("abcd"), hard("efgh")]);
        let mut mode = mode_at(text, at(0, 2));
        mode.toggle_selection(SelectionKind::Characters);
        go(&mut mode, &[Down]);
        mode.toggle_selection(SelectionKind::Rows);
        assert_eq!(mode.selected_text().as_deref(), Some("abcd\nefgh"));
        mode.toggle_selection(SelectionKind::Characters);
        assert_eq!(mode.selected_text().as_deref(), Some("cd\nefg"));
    }
}
