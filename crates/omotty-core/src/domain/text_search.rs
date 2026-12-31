//! Finding what the user looks for in the text of a terminal.

use std::ops::Range;

use crate::domain::logical_line::LogicalLine;
use crate::domain::screen_text::{Position, RowSpan, ScreenText};

/// Which way a search goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// To what was written later, as `/` searches.
    Down,
    /// To what was written earlier, as `?` searches.
    Up,
}

impl Direction {
    /// The other way.
    pub fn opposite(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
        }
    }
}

/// The text the user looks for, character by character.
///
/// Capitals tell from small letters only when the text has any, as with Vim's `smartcase`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    characters: Vec<char>,
    exact: bool,
}

impl Pattern {
    /// A search for `text`, or `None` when that is empty.
    pub fn new(text: &str) -> Option<Self> {
        let exact = text.chars().any(char::is_uppercase);
        let characters: Vec<char> = read(text, exact).map(|(_, character)| character).collect();
        (!characters.is_empty()).then_some(Self { characters, exact })
    }

    /// The bytes of `line` the pattern matches, from the left, none twice.
    fn matches_in(&self, line: &str) -> Vec<Range<usize>> {
        let characters: Vec<(usize, char)> = read(line, self.exact).collect();
        let wanted = self.characters.len();
        let mut found = Vec::new();
        let mut from = 0;
        while let Some(window) = characters.get(from..from + wanted) {
            let same = window
                .iter()
                .map(|(_, character)| character)
                .eq(&self.characters);
            if same {
                let last = window[wanted - 1].0;
                let end = line[last..].chars().next().map_or(0, char::len_utf8) + last;
                found.push(window[0].0..end);
                from += wanted;
                // What is left of a letter that stands for several, such as `ß`, would match a second time.
                from += characters[from..]
                    .iter()
                    .take_while(|(byte, _)| *byte == last)
                    .count();
            } else {
                from += 1;
            }
        }
        found
    }

    /// The cells of `text` in `rows` that hold a match, row by row from the top.
    // Not looked for in the lines as a whole, as this is asked for at every frame and one line can be all there is of a long history.
    // A text that overlaps itself may thus be found a few cells beside where [`Self::next`] finds it, when it repeats without a gap from above the rows on.
    pub fn matches(&self, text: &ScreenText, rows: Range<usize>) -> Vec<RowSpan> {
        // Wide characters are the fewest a row can hold.
        let beside = self.characters.len().div_ceil((text.cols / 2).max(1));
        let read = rows.start.saturating_sub(beside)..rows.end.saturating_add(beside);
        LogicalLine::parts(text, read)
            .flat_map(|line| {
                self.matches_in(line.text())
                    .into_iter()
                    .flat_map(|bytes| line.spans(text, bytes))
                    .collect::<Vec<_>>()
            })
            .filter(|span| rows.contains(&span.row))
            .collect()
    }

    /// Where the match closest to `from` in `direction` starts, one starting at `from` itself left aside, or closest to the end the search sets out from for `None`.
    pub fn next(
        &self,
        text: &ScreenText,
        from: Option<Position>,
        direction: Direction,
    ) -> Option<Position> {
        let last = text.rows.len().checked_sub(1)?;
        match direction {
            Direction::Down => {
                let start = from.map_or(0, |from| from.row);
                LogicalLine::over(text, start..last + 1).find_map(|line| {
                    self.starts_in(&line, text)
                        .find(|&at| from.is_none_or(|from| at > from))
                })
            }
            Direction::Up => {
                let start = from.map_or(last, |from| from.row.min(last));
                LogicalLine::back_from(text, start).find_map(|line| {
                    self.starts_in(&line, text)
                        .filter(|&at| from.is_none_or(|from| at < from))
                        .last()
                })
            }
        }
    }

    fn starts_in(&self, line: &LogicalLine, text: &ScreenText) -> impl Iterator<Item = Position> {
        self.matches_in(line.text())
            .into_iter()
            .filter_map(|bytes| {
                let first = *line.spans(text, bytes).first()?;
                Some(Position {
                    row: first.row,
                    col: first.first,
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
    }
}

/// The characters of `text` and the byte each comes from, without a difference between small letters and capitals unless `exact`.
fn read(text: &str, exact: bool) -> impl Iterator<Item = (usize, char)> + '_ {
    text.char_indices().flat_map(move |(byte, character)| {
        let kept = exact.then_some(character);
        let folded = (!exact).then(|| folded(character));
        kept.into_iter()
            .chain(folded.into_iter().flatten())
            .map(move |character| (byte, character))
    })
}

/// What `character` has in common with every other form of the same letter.
// Not the small letter alone, as `ς` and `σ` are both small and share only their capital.
// The small letter comes first all the same, because the capital `ẞ` has none but itself while that of `ß` is `SS`.
fn folded(character: char) -> impl Iterator<Item = char> {
    character
        .to_lowercase()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::screen_text::tests::{at, hard, screen, soft};

    fn pattern(text: &str) -> Pattern {
        Pattern::new(text).unwrap()
    }

    fn found<'a>(text: &str, line: &'a str) -> Vec<&'a str> {
        pattern(text)
            .matches_in(line)
            .into_iter()
            .map(|bytes| &line[bytes])
            .collect()
    }

    /// Where the search for `text` gets, match after match, from `from` on.
    fn trail(
        text: &str,
        shown: &ScreenText,
        from: Option<Position>,
        direction: Direction,
    ) -> Vec<Position> {
        let pattern = pattern(text);
        std::iter::successors(pattern.next(shown, from, direction), |&at| {
            pattern.next(shown, Some(at), direction)
        })
        .collect()
    }

    #[test]
    fn small_letters_match_capitals_and_capitals_only_themselves() {
        assert_eq!(
            found("error", "Error: ERROR error"),
            ["Error", "ERROR", "error"]
        );
        assert_eq!(found("Error", "Error: ERROR error"), ["Error"]);
    }

    #[test]
    fn what_means_something_in_a_regular_expression_is_looked_for_as_it_is() {
        assert_eq!(found("a.b[", "a.b[ axb["), ["a.b["]);
    }

    #[test]
    fn characters_of_several_bytes_and_those_that_grow_when_lowered_are_matched_whole() {
        assert_eq!(found("字", "漢字x字"), ["字", "字"]);
        assert_eq!(found("i\u{307}", "xİy"), ["İ"]);
    }

    #[test]
    fn letters_with_several_small_or_capital_forms_match_in_all_of_them() {
        for (text, line, matched) in [
            ("ς", "Σσς", vec!["Σ", "σ", "ς"]),
            ("σ", "Σσς", vec!["Σ", "σ", "ς"]),
            // The micro sign and the Greek letter.
            ("\u{b5}s", "3\u{b5}s 3\u{3bc}s", vec!["\u{b5}s", "\u{3bc}s"]),
            (
                "\u{3bc}s",
                "3\u{b5}s 3\u{3bc}s",
                vec!["\u{b5}s", "\u{3bc}s"],
            ),
            ("ß", "ßẞ SS", vec!["ß", "ẞ", "SS"]),
            ("strasse", "Straße STRASSE", vec!["Straße", "STRASSE"]),
            ("ŉ", "xŉ", vec!["ŉ"]),
        ] {
            assert_eq!(found(text, line), matched, "{text}");
        }
    }

    #[test]
    fn a_letter_that_stands_for_several_is_matched_once_and_whole() {
        for (text, line, matched) in [
            ("s", "aßs", vec!["ß", "s"]),
            ("sa", "ßa", vec!["ßa"]),
            ("as", "aßs", vec!["aß"]),
            ("n", "ŉn", vec!["ŉ", "n"]),
        ] {
            assert_eq!(found(text, line), matched, "{text}");
        }
        let shown = screen(4, &[hard("aßb"), hard("字ß")]);
        let span = |row, first, last| RowSpan { row, first, last };
        assert_eq!(
            pattern("s").matches(&shown, 0..2),
            [span(0, 1, 1), span(1, 2, 2)]
        );
    }

    #[test]
    fn a_capital_looks_for_no_other_form() {
        assert_eq!(found("Σ", "Σσς"), ["Σ"]);
        assert_eq!(found("\u{39c}s", "\u{39c}s \u{3bc}s \u{b5}s"), ["\u{39c}s"]);
        assert_eq!(found("SS", "SS ss ß"), ["SS"]);
    }

    #[test]
    fn letters_without_a_capital_match_only_themselves() {
        assert_eq!(found("か", "かカが"), ["か"]);
        assert_eq!(found("ー", "ー一-"), ["ー"]);
        assert_eq!(found("1", "1１①"), ["1"]);
    }

    #[test]
    fn no_text_is_nothing_to_look_for() {
        assert_eq!(Pattern::new(""), None);
        assert_eq!(found("abc", ""), [""; 0]);
    }

    #[test]
    fn a_search_goes_from_match_to_match_and_stops_at_the_end() {
        let shown = screen(8, &[hard("ab ab"), hard("x"), hard("ab")]);
        let (first, second, third) = (at(0, 0), at(0, 3), at(2, 0));
        for (from, direction, places) in [
            (None, Direction::Down, vec![first, second, third]),
            (Some(first), Direction::Down, vec![second, third]),
            (Some(at(0, 1)), Direction::Down, vec![second, third]),
            (None, Direction::Up, vec![third, second, first]),
            (Some(third), Direction::Up, vec![second, first]),
            (Some(at(0, 4)), Direction::Up, vec![second, first]),
        ] {
            assert_eq!(trail("ab", &shown, from, direction), places, "{from:?}");
        }
    }

    #[test]
    fn a_match_broken_by_the_edge_is_found_from_every_row_of_its_line() {
        let shown = screen(4, &[hard("xxab"), soft("cdxx"), soft("xx")]);
        let start = Some(at(0, 2));
        assert_eq!(pattern("abcd").next(&shown, None, Direction::Down), start);
        for from in [at(1, 1), at(2, 0)] {
            let up = pattern("abcd").next(&shown, Some(from), Direction::Up);
            assert_eq!(up, start, "{from:?}");
        }
    }

    #[test]
    fn the_cells_of_every_match_in_the_rows_asked_for_are_named() {
        let shown = screen(4, &[hard("xx字"), soft("a字"), hard("字a")]);
        let span = |row, first, last| RowSpan { row, first, last };
        assert_eq!(
            pattern("字a").matches(&shown, 0..3),
            [span(0, 2, 3), span(1, 0, 0), span(2, 0, 2)]
        );
        assert_eq!(pattern("字a").matches(&shown, 1..2), [span(1, 0, 0)]);
    }

    #[test]
    fn a_match_that_reaches_over_all_the_rows_asked_for_is_named_in_them() {
        let shown = screen(
            4,
            &[
                hard("xxab"),
                soft("字字"),
                soft("cdef"),
                soft("字字"),
                soft("ghxx"),
            ],
        );
        let span = |row| RowSpan {
            row,
            first: 0,
            last: 3,
        };
        let long = pattern("ab字字cdef字字gh");
        assert_eq!(long.matches(&shown, 2..3), [span(2)]);
        assert_eq!(long.matches(&shown, 1..4), [span(1), span(2), span(3)]);
        assert_eq!(pattern("ab字字cdef字字gx").matches(&shown, 2..3), []);
    }
}
