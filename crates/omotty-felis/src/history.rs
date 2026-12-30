//! Everything a session showed, read from the daemon at one moment and kept here from then on.

use std::borrow::Cow;
use std::fmt::Write as _;

use anyhow::Context as _;
use felis_client_core::Offer;
use felis_grid::{AltScreenRows, Cell, Grapheme, Grid, ScreenBuffer, char_cell_width, row_ansi};
use felis_protocol::MessageKind;
use felis_protocol::messages::{
    ConnToClientMsg, RegionSource, RegionToClientMsg, RegionToDaemonMsg,
};
use felis_transport::{Delivery, Incoming};
use felis_vt::Parser;
use omotty_core::domain::screen_text::{Position, ScreenText, TextRow};

use crate::dial::Dial;
use crate::screen_text::screen_text;

/// The rows a session showed, from the oldest the daemon kept to the bottom of the screen, with their colors.
// Kept as the escape sequences they came in, because laying them out takes a grid of cells many times their size, and only a screenful is ever on screen.
#[derive(Debug, Clone, Default)]
pub struct History {
    cols: u16,
    rows: Vec<Row>,
}

/// The end of a row whose text is to be found again among rows of another width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowEnd {
    /// Its first character.
    First,
    /// Its last character.
    Last,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Row {
    /// The text with the escape sequences that color it.
    styled: String,
    /// Whether the row goes on from the one above because the text ran past the edge.
    continued: bool,
}

impl Row {
    /// The row of `cells`, whose styles and longer characters `screen` holds.
    fn of(cells: &[Cell], continued: bool, screen: &ScreenBuffer) -> Self {
        let styled = row_ansi(cells, screen.cluster_table(), screen.style_table());
        Self {
            styled: String::from_utf8_lossy(&styled).into_owned(),
            continued,
        }
    }

    /// The text without the space at its end that stands for the cell a wide character left empty where it went on in the `next` row.
    ///
    /// A colored space that was written there between two wide characters is left out too, as nothing tells it from such a cell.
    // The daemon sends a space for an empty cell that has a color, and a program that writes one into the last cell between two wide characters is rarer than wide text that wraps.
    fn up_to_edge(&self, next: &Self) -> Cow<'_, str> {
        let wide = |character: Option<char>| character.is_some_and(|it| char_cell_width(it) == 2);
        let colored = self.styled.strip_suffix(RESET);
        match colored.and_then(|text| text.strip_suffix(' ')) {
            Some(text)
                if next.continued
                    && wide(characters(text).last())
                    && wide(characters(&next.styled).next()) =>
            {
                Cow::Owned(format!("{text}{RESET}"))
            }
            _ => Cow::Borrowed(&self.styled),
        }
    }
}

/// The text of each of `rows` as [`Row::up_to_edge`] has it.
fn up_to_edges(rows: &[Row]) -> impl Iterator<Item = Cow<'_, str>> {
    let nexts = rows.iter().skip(1).map(Some).chain([None]);
    rows.iter().zip(nexts).map(|(row, next)| match next {
        Some(next) => row.up_to_edge(next),
        None => Cow::Borrowed(row.styled.as_str()),
    })
}

/// What ends a row whose last character is colored.
const RESET: &str = "\x1b[0m";

/// The characters of `styled` without the escape sequences that color them.
fn characters(styled: &str) -> impl Iterator<Item = char> {
    let mut coloring = false;
    styled.chars().filter(move |&character| {
        let shown = !coloring && character != '\x1b';
        coloring = character == '\x1b' || (coloring && character != 'm');
        shown
    })
}

/// How many rows are laid out at a time when the text of all of them is read, as a grid has room for no more than 65535.
const CHUNK: usize = 1000;

impl History {
    /// Reads the history of `session`, whose screen is `cols` cells wide.
    ///
    /// # Errors
    /// Fails when no daemon is running, or the one running does not have the session.
    pub(crate) async fn read(session: u128, cols: u16) -> anyhow::Result<Self> {
        let mut conn = Dial::OnlyRunning.connect(Offer::ops()).await?;
        conn.open_session_stream(&RegionToDaemonMsg::Rows {
            source: RegionSource::Scrollback,
            ansi: true,
            max_rows: None,
            session: Some(session),
        })
        .await
        .context("ask for the history of the session")?;
        let mut rows = Vec::new();
        while let Some(frame) = conn.next_frame().await? {
            match conn.driver.classify(&frame)? {
                Incoming::Control(ConnToClientMsg::End { .. }) => return Ok(Self { cols, rows }),
                Incoming::Control(ConnToClientMsg::Error { detail, .. }) => {
                    anyhow::bail!("read the history of the session: {detail}")
                }
                Incoming::Payload(payload) if payload.kind == MessageKind::Region => {
                    let delivery = conn.driver.decode::<RegionToClientMsg>(&payload)?;
                    if let Delivery::Deliver(delivered) = delivery
                        && let RegionToClientMsg::Row {
                            text,
                            ansi,
                            soft_wrap_continued,
                            ..
                        } = delivered.msg
                    {
                        rows.push(Row {
                            styled: ansi.unwrap_or(text),
                            continued: soft_wrap_continued,
                        });
                    }
                }
                _ => {}
            }
        }
        anyhow::bail!("the daemon hung up in the middle of the history")
    }

    /// The rows of `screen` alone.
    pub(crate) fn of_screen(screen: &ScreenBuffer) -> Self {
        let rows = (0..screen.rows())
            .map(|row| {
                let cells = screen.row_content(row).unwrap_or_default();
                let continued = screen.row_soft_wrap_continued(row);
                Row::of(cells, continued, screen)
            })
            .collect();
        Self {
            cols: screen.cols(),
            rows,
        }
    }

    /// The same lines on a screen `cols` cells wide, over as many rows as each of them takes there.
    ///
    /// To be asked of the history as it was read, because rows once broken anew do not come back as they were.
    pub fn laid_out(&self, cols: u16) -> Self {
        let mut ruler = Ruler::new(cols);
        // A line whose rows fit is left alone even when they leave room, because where the program erased the end of a row the next one would move up into it.
        let mut stays = |line: &[Row]| {
            (line.len() == 1 || cols == self.cols) && line.iter().all(|row| ruler.fits(&row.styled))
        };
        let mut rows = Vec::with_capacity(self.rows.len());
        let mut broken: Vec<&[Row]> = Vec::new();
        for line in self.lines() {
            if stays(line) {
                break_lines(&mut broken, cols, &mut rows);
                rows.extend_from_slice(line);
                continue;
            }
            broken.push(line);
            if broken.len() == CHUNK {
                break_lines(&mut broken, cols, &mut rows);
            }
        }
        break_lines(&mut broken, cols, &mut rows);
        // The line the oldest row belongs to may have begun before what the daemon kept.
        if let (Some(laid_out), Some(read)) = (rows.first_mut(), self.rows.first()) {
            laid_out.continued = read.continued;
        }
        Self { cols, rows }
    }

    /// How many rows there are.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// How many rows there are down to the last one with anything in it.
    pub(crate) fn written(&self) -> usize {
        let last = self.rows.iter().rposition(|row| !row.styled.is_empty());
        last.map_or(0, |last| last + 1)
    }

    /// Takes away the rows past the first `len`, or adds empty ones up to there.
    pub(crate) fn set_len(&mut self, len: usize) {
        self.rows.resize_with(len, Row::default);
    }

    /// The row of `other`, which has the same lines laid out for another width, that shows what is at `end` of `row` here.
    ///
    /// One past the last row when `other` ends before the line of `row`.
    pub(crate) fn row_in(&self, other: &Self, row: usize, end: RowEnd) -> usize {
        let mut above = 0;
        let mut others_above = 0;
        let mut others = other.lines();
        for line in self.lines() {
            let there = others.next().unwrap_or_default();
            if row < above + line.len() {
                return others_above + row_in_line(line, there, row - above, end);
            }
            above += line.len();
            others_above += there.len();
        }
        others_above
    }

    /// The rows of each line, which are several where its text ran past the edge.
    fn lines(&self) -> impl Iterator<Item = &[Row]> {
        self.rows.chunk_by(|_, next| next.continued)
    }

    /// How many cells wide the rows are.
    pub fn cols(&self) -> u16 {
        self.cols
    }

    /// The text of every row, with the cursor at its top-left cell.
    pub fn text(&self) -> ScreenText {
        self.text_of(&self.rows)
    }

    /// The text of the `height` rows from `top` on, with the cursor at the start of the last one with anything in it.
    pub(crate) fn screen_text(&self, top: usize, height: u16) -> ScreenText {
        let below = self.rows.get(top..).unwrap_or_default();
        let mut text = self.text_of(&below[..below.len().min(usize::from(height))]);
        let last = text.rows.iter().rposition(|row| !row.cells.is_empty());
        text.cursor.row = last.unwrap_or(0);
        text
    }

    fn text_of(&self, rows: &[Row]) -> ScreenText {
        let mut read = Vec::with_capacity(rows.len());
        let texts: Vec<Cow<'_, str>> = up_to_edges(rows).collect();
        for (texts, rows) in texts.chunks(CHUNK).zip(rows.chunks(CHUNK)) {
            let laid_out = screen_text(self.lay_out(texts, texts.len()).screen());
            let cells = laid_out.rows.into_iter().map(|row| row.cells);
            read.extend(cells.zip(rows).map(|(cells, row)| TextRow {
                cells,
                continued: row.continued,
            }));
        }
        ScreenText {
            cols: usize::from(self.cols),
            rows: read,
            cursor: Position::default(),
        }
    }

    /// A grid showing the `height` rows from `top` on.
    pub fn screen(&self, top: usize, height: u16) -> Grid {
        let rows = self.rows.get(top..).unwrap_or_default();
        let shown = rows.iter().take(usize::from(height));
        let texts: Vec<&str> = shown.map(|row| row.styled.as_str()).collect();
        self.lay_out(&texts, usize::from(height))
    }

    fn lay_out(&self, texts: &[impl AsRef<str>], height: usize) -> Grid {
        let mut grid = Grid::new(u16::try_from(height).unwrap_or(u16::MAX).max(1), self.cols);
        let mut written = String::new();
        for (index, text) in texts.iter().enumerate() {
            // Placed one by one rather than joined with line breaks, because a row as wide as the grid would otherwise be followed by an empty one or not, depending on how it ends.
            let _ = write!(written, "\x1b[{};1H{}", index + 1, text.as_ref());
        }
        Parser::new().advance(&mut grid, written.as_bytes());
        grid
    }
}

/// The row of `there` that shows what is at `end` of the row `at` of `line`, both being the rows of one line.
fn row_in_line(line: &[Row], there: &[Row], at: usize, end: RowEnd) -> usize {
    // Not left to the count, as a row that the program erased in the middle of a line has no character to go by.
    if line == there {
        return at;
    }
    let lengths = |rows| up_to_edges(rows).map(|text| characters(&text).count());
    let before = |rows: usize| lengths(line).take(rows).sum::<usize>();
    let character = match end {
        RowEnd::First => before(at),
        RowEnd::Last => before(at + 1).saturating_sub(1),
    };
    let mut seen = 0;
    lengths(there)
        .position(|length| {
            seen += length;
            character < seen
        })
        .unwrap_or(there.len().saturating_sub(1))
}

/// Tells whether text fits a row of a screen.
struct Ruler(Grid);

impl Ruler {
    fn new(cols: u16) -> Self {
        Self(Grid::with_scrollback(2, cols, 0))
    }

    fn fits(&mut self, styled: &str) -> bool {
        // No cell takes less than a byte, which spares nearly all rows from being printed.
        if styled.len() <= usize::from(self.0.cols()) {
            return true;
        }
        let mut parser = Parser::new();
        parser.advance(&mut self.0, b"\x1b[H");
        parser.advance(&mut self.0, styled.as_bytes());
        self.0.cursor().row == 0
    }
}

/// Empties `lines` into `rows`, broken where the edge of a screen `cols` cells wide falls.
// Printed rather than cut by the width of the characters, as the grid knows best which of them it draws as one.
fn break_lines(lines: &mut Vec<&[Row]>, cols: u16, rows: &mut Vec<Row>) {
    if lines.is_empty() {
        return;
    }
    let texts: Vec<String> = lines
        .drain(..)
        .map(|line| up_to_edges(line).collect())
        .collect();
    // A row that is broken is full but for the cell a wide character may leave.
    let filled = usize::from(cols).saturating_sub(1).max(1);
    let room = texts.iter().map(|text| text.len() / filled + 1).sum();
    let mut grid = Grid::with_scrollback(1, cols, room);
    Parser::new().advance(&mut grid, texts.join("\r\n").as_bytes());
    let broken = grid.rows_with_wrap(AltScreenRows::Include);
    rows.extend(broken.map(|(cells, continued)| {
        // The grid gives the empty cells of a row it scrolls into view the color of the text, which would make spaces of them.
        let written = cells
            .iter()
            .rposition(|cell| cell.grapheme != Grapheme::Empty);
        let cells = &cells[..written.map_or(0, |last| last + 1)];
        Row::of(cells, continued, grid.screen())
    }));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::screen_text::tests::grid_with;
    use omotty_core::domain::screen_text::TextCell;

    pub(crate) fn history(cols: u16, rows: &[(&str, bool)]) -> History {
        History {
            cols,
            rows: rows
                .iter()
                .map(|&(styled, continued)| Row {
                    styled: styled.to_owned(),
                    continued,
                })
                .collect(),
        }
    }

    pub(crate) fn read(text: &ScreenText) -> Vec<String> {
        text.rows
            .iter()
            .map(|row| {
                row.cells
                    .iter()
                    .map(|cell| match cell {
                        TextCell::Char(text) => text.as_str(),
                        TextCell::Blank => "_",
                        TextCell::Spacer => "",
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn the_text_is_that_of_every_row_without_its_colors() {
        let text = history(
            4,
            &[
                ("abcd", false),
                ("\x1b[31mef\x1b[0m", true),
                ("", false),
                ("字x ", false),
            ],
        )
        .text();
        assert_eq!(read(&text), ["abcd", "ef", "", "字x "]);
        let continued: Vec<bool> = text.rows.iter().map(|row| row.continued).collect();
        assert_eq!(continued, [false, true, false, false]);
        assert_eq!(text.cols, 4);
    }

    #[test]
    fn rows_past_the_first_chunk_are_read_too() {
        let numbers: Vec<String> = (0..CHUNK * 2 + 1).map(|row| row.to_string()).collect();
        let rows: Vec<(&str, bool)> = numbers.iter().map(|row| (row.as_str(), false)).collect();
        assert_eq!(read(&history(5, &rows).text()), numbers);
    }

    /// The rows of `history`, each with whether it goes on from the one above.
    fn rows(history: &History) -> Vec<(String, bool)> {
        let text = history.text();
        let continued = text.rows.iter().map(|row| row.continued);
        read(&text).into_iter().zip(continued).collect()
    }

    fn owned(rows: &[(&str, bool)]) -> Vec<(String, bool)> {
        rows.iter()
            .map(|&(text, continued)| (text.to_owned(), continued))
            .collect()
    }

    #[test]
    fn a_row_too_wide_for_the_screen_goes_on_in_the_next_one() {
        let history = history(4, &[("abcdefgh", false), ("ij", true), ("xy", false)]);
        assert_eq!(
            rows(&history.laid_out(4)),
            owned(&[("abcd", false), ("efgh", true), ("ij", true), ("xy", false)])
        );
    }

    #[test]
    fn rows_that_fit_the_screen_they_were_read_from_stay_as_they_are() {
        let given = [("ab", true), ("c", true), ("", false), ("字字", false)];
        assert_eq!(rows(&history(4, &given).laid_out(4)), owned(&given));
    }

    #[test]
    fn the_rows_of_a_line_are_joined_and_broken_anew_for_another_width() {
        let history = history(
            4,
            &[("ab字", false), ("cd", true), ("", false), ("efg", false)],
        );
        assert_eq!(
            rows(&history.laid_out(3)),
            owned(&[
                ("ab", false),
                ("字c", true),
                ("d", true),
                ("", false),
                ("efg", false)
            ])
        );
        assert_eq!(
            rows(&history.laid_out(9)),
            owned(&[("ab字cd", false), ("", false), ("efg", false)])
        );
    }

    #[test]
    fn a_row_is_found_again_by_the_text_at_either_end_of_it() {
        let given = [
            ("x", false),
            ("abcd", false),
            ("efgh", true),
            ("ij", true),
            ("y", false),
        ];
        let history = history(4, &given);
        for (cols, end, found) in [
            (4, RowEnd::First, [0, 1, 2, 3, 4]),
            (6, RowEnd::First, [0, 1, 1, 2, 3]),
            (6, RowEnd::Last, [0, 1, 2, 2, 3]),
            (3, RowEnd::First, [0, 1, 2, 3, 5]),
            (3, RowEnd::Last, [0, 2, 3, 4, 5]),
        ] {
            let other = history.laid_out(cols);
            let rows = [0, 1, 2, 3, 4].map(|row| history.row_in(&other, row, end));
            assert_eq!(rows, found, "{cols} {end:?}");
        }
    }

    #[test]
    fn a_row_without_text_is_found_again_in_a_line_that_stays_as_it_is() {
        let history = history(4, &[("abcd", false), ("", true), ("ij", true)]);
        let other = history.laid_out(4);
        for end in [RowEnd::First, RowEnd::Last] {
            let rows = [0, 1, 2].map(|row| history.row_in(&other, row, end));
            assert_eq!(rows, [0, 1, 2], "{end:?}");
        }
    }

    #[test]
    fn a_line_broken_anew_keeps_its_colors() {
        let red = "\x1b[31mabcd\x1b[0m";
        let laid_out = history(4, &[(red, false)]).laid_out(2);
        let colors = |row: u16| {
            let screen = laid_out.screen(0, 2);
            let cell = *screen.screen().cell(row, 1).unwrap();
            screen.style(cell.style).fg
        };
        let red = history(4, &[(red, false)]).screen(0, 1);
        let red = red.style(red.screen().cell(0, 0).unwrap().style).fg;
        assert_eq!((colors(0), colors(1)), (red, red));
    }

    /// The last two rows of wide characters on red, which leave the last of five cells empty where they go on in the next row.
    fn wrapped_wide() -> History {
        // The grid colors the empty cells of the rows it scrolls into view alone.
        let grid = grid_with(2, 5, "\r\n\x1b[41mあいうえお\x1b[0m".as_bytes());
        History::of_screen(grid.screen())
    }

    #[test]
    fn the_cell_a_wide_character_left_at_the_edge_is_no_space() {
        assert_eq!(
            rows(&wrapped_wide()),
            owned(&[("うえ", true), ("お   ", true)])
        );
        assert_eq!(
            rows(&wrapped_wide().laid_out(9)),
            owned(&[("うえお   ", true)])
        );
    }

    #[test]
    fn the_cell_a_wide_character_left_at_the_edge_keeps_its_color() {
        let shown = wrapped_wide().screen(0, 1);
        let style = |col| shown.style(shown.screen().cell(0, col).unwrap().style).bg;
        assert_eq!(style(4), style(0));
    }

    #[test]
    fn a_space_at_the_edge_that_was_written_stays() {
        let written = [
            [("\x1b[41mabcd \x1b[0m", false), ("字", true)],
            [("字字 ", false), ("字", true)],
            [("\x1b[41m字字 \x1b[0m", false), ("a", true)],
            [("\x1b[41m字字 \x1b[0m", false), ("字", false)],
        ];
        for given in written {
            let text = rows(&history(5, &given));
            assert!(text[0].0.ends_with(' '), "{given:?}");
        }
    }

    #[test]
    fn a_colored_line_broken_anew_is_followed_by_no_spaces() {
        assert_eq!(
            rows(&history(9, &[("\x1b[41mabcdef\x1b[0m", false)]).laid_out(4)),
            owned(&[("abcd", false), ("ef", true)])
        );
    }

    #[test]
    fn a_line_longer_than_a_grid_is_high_is_broken_whole() {
        let long = "x".repeat(70_000);
        assert_eq!(history(80, &[(&long, false)]).laid_out(1).len(), 70_000);
    }

    #[test]
    fn a_screen_shows_the_rows_from_its_top_on() {
        let history = history(
            3,
            &[("a", false), ("bcd", false), ("e", true), ("f", false)],
        );
        let shown = |top, height| read(&screen_text(history.screen(top, height).screen()));
        assert_eq!(shown(1, 2), ["bcd", "e"]);
        assert_eq!(shown(3, 2), ["f", ""]);
        assert_eq!(shown(9, 1), [""]);
    }
}
