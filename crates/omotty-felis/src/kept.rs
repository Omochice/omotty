//! What a terminal goes on with once its session tells nothing more.

use std::cell::Cell;
use std::sync::Arc;

use felis_grid::{Grid, ScreenBuffer};
use omotty_core::domain::screen_text::ScreenText;
use omotty_core::domain::scroll::{Distance, Scroll};

use crate::history::{History, RowEnd};

/// The rows a session showed as far as they were kept, and which of them are in view.
///
/// The size of the pane says how much is in view, and takes none of it away.
pub struct Kept {
    /// The rows as they came, for every other width to be laid out from.
    source: Arc<History>,
    /// Where the last screen is in the source, or `None` when the session went on after it was shown.
    last: Option<LastScreen>,
    /// The rows laid out for the pane, never fewer than it is high.
    rows: Arc<History>,
    height: u16,
    /// How many of the rows lie under those in view.
    below: Cell<usize>,
    /// Whether the rows are those of the whole history rather than of the last screen alone.
    whole: bool,
}

#[derive(Clone, Copy)]
struct LastScreen {
    height: u16,
    cols: u16,
    /// How many rows of the source lie under it, as a terminal scrolled back when its session ended has them.
    under: usize,
}

impl Kept {
    /// Goes on with `screen` alone, all of it in view.
    pub(crate) fn last_screen(screen: &ScreenBuffer) -> Self {
        let source = Arc::new(History::of_screen(screen));
        Self {
            rows: Arc::clone(&source),
            source,
            last: Some(LastScreen {
                height: screen.rows(),
                cols: screen.cols(),
                under: 0,
            }),
            height: screen.rows(),
            below: Cell::new(0),
            whole: false,
        }
    }

    /// Goes on with `history`, leaving in view what is when that has the last screen with `under` rows below it, and showing its end otherwise.
    ///
    /// One without any rows is left out.
    pub(crate) fn take_up(&mut self, mut history: Arc<History>, under: usize) {
        if history.is_empty() {
            return;
        }
        let last = self.last.and_then(|last| {
            let height = usize::from(last.height);
            if history.len() < height {
                // The session may have ended before it took the height of a taller pane, which the screen had already.
                Arc::make_mut(&mut history).set_len(height);
            }
            let under = under.min(history.len() - height);
            has_screen(&history, &self.source, under).then_some(LastScreen { under, ..last })
        });
        if last.is_none() {
            // How high the session was in the end is not known, and its empty rows would push the text out of a lower pane.
            let written = history.written();
            Arc::make_mut(&mut history).set_len(written);
        }
        let cols = self.rows.cols();
        self.last = last;
        self.source = history;
        self.whole = true;
        self.rows = Arc::new(self.source.laid_out(cols));
        self.fill();
        self.put_below(match last {
            Some(last) => self.below.get() + self.under_last_screen(last),
            None => 0,
        });
    }

    /// Shows as much as fits a pane of `height` rows and `cols` columns, going on from what is at the bottom of the view.
    pub(crate) fn resize(&mut self, height: u16, cols: u16) {
        let below = self.below.get();
        // At the bottom it stays there, whatever becomes of the empty rows that end it.
        let mut last = (below > 0).then(|| self.rows.len() - 1 - below);
        self.height = height;
        if cols != self.rows.cols() {
            let rows = self.source.laid_out(cols);
            last = last.map(|last| self.rows.row_in(&rows, last, RowEnd::Last));
            self.rows = Arc::new(rows);
        }
        self.fill();
        self.put_below(last.map_or(0, |last| (self.rows.len() - 1).saturating_sub(last)));
    }

    /// Ends the rows with as many empty ones as the pane has room for under the text, as far as the last screen had them.
    fn fill(&mut self) {
        let written = self.rows.written();
        let height = usize::from(self.height);
        let as_before = self.last.map_or(0, |last| {
            let empty = self.source.len() - self.source.written();
            let screen_from = self.source.len() - usize::from(last.height);
            let screen_from = self.source.row_in(&self.rows, screen_from, RowEnd::First);
            (screen_from + height).min(written + empty)
        });
        let len = as_before.max(written).max(height);
        Arc::make_mut(&mut self.rows).set_len(len);
    }

    fn under_last_screen(&self, last: LastScreen) -> usize {
        let last = self.source.len() - 1 - last.under;
        let last = self.source.row_in(&self.rows, last, RowEnd::Last);
        (self.rows.len() - 1).saturating_sub(last)
    }

    fn put_below(&self, below: usize) {
        self.below
            .set(below.min(self.rows.len() - usize::from(self.height)));
    }

    /// Scrolls through the rows, whose bottom is where the session ended.
    pub(crate) fn scroll(&self, scroll: Scroll) {
        match scroll.distance(self.height) {
            Distance::Rows(rows) => self.scroll_lines(rows),
            Distance::ToTop => self.put_below(usize::MAX),
            Distance::ToBottom => self.put_below(0),
        }
    }

    /// Scrolls by `lines`, up when positive and down when negative.
    pub(crate) fn scroll_lines(&self, lines: i32) {
        let lines = isize::try_from(lines).unwrap_or_default();
        self.put_below(self.below.get().saturating_add_signed(lines));
    }

    /// How many cells wide the history is that the daemon may still have beyond the rows, or `None` when there is no more to ask for.
    pub(crate) fn asks_for(&self) -> Option<u16> {
        (!self.whole).then_some(self.source.cols())
    }

    /// The rows laid out for the pane, from the oldest on.
    pub fn rows(&self) -> &Arc<History> {
        &self.rows
    }

    /// How many rows are in view.
    pub fn height(&self) -> u16 {
        self.height
    }

    /// How many rows lie under those in view.
    pub fn below(&self) -> usize {
        self.below.get()
    }

    /// The first of the rows in view.
    pub fn top(&self) -> usize {
        self.rows.len() - usize::from(self.height) - self.below.get()
    }

    /// Whether the rows in view are those of the last screen, row by row.
    pub fn shows_last_screen(&self) -> bool {
        self.last.is_some_and(|last| {
            (self.height, self.rows.cols()) == (last.height, last.cols)
                && self.below.get() == self.under_last_screen(last)
        })
    }

    /// A grid showing the rows in view.
    pub fn screen(&self) -> Grid {
        self.rows.screen(self.top(), self.height)
    }

    /// The text of the rows in view.
    pub fn screen_text(&self) -> ScreenText {
        self.rows.screen_text(self.top(), self.height)
    }
}

/// Whether `history` reads as `screen` does where it has `under` rows left below that.
// Not taken for granted, because a session that ended while the connection was down went on after the last screen that arrived.
fn has_screen(history: &History, screen: &History, under: usize) -> bool {
    // Laid out for the screen, because text past its edge would be written over by the next row and not be missed.
    let rows = history.laid_out(screen.cols());
    let Some(top) = rows.len().checked_sub(screen.len() + under) else {
        return false;
    };
    let height = u16::try_from(screen.len()).unwrap_or(u16::MAX);
    let there = rows.screen_text(top, height).rows;
    let here = screen.text().rows;
    there
        .iter()
        .zip(&here)
        .all(|(there, here)| there.reads_as(here))
}

/// The rows of `history` as the daemon has it, laid out like those `kept`, or these when there are fewer of the others.
pub(crate) fn beyond(kept: &Arc<History>, history: &History) -> Arc<History> {
    let mut rows = history.laid_out(kept.cols());
    // A pane taller than the last screen shows empty rows the daemon knows nothing of, and copy mode finds its place by all that is on screen.
    let empty = |rows: &History| rows.len() - rows.written();
    rows.set_len(rows.len() + empty(kept).saturating_sub(empty(&rows)));
    if rows.len() < kept.len() {
        return Arc::clone(kept);
    }
    Arc::new(rows)
}

#[cfg(test)]
mod tests {
    use omotty_core::domain::copy_mode::CopyMode;

    use super::*;
    use crate::history::tests::{history, read};
    use crate::screen_text::tests::grid_with;

    fn kept(rows: u16, cols: u16, bytes: &[u8]) -> Kept {
        Kept::last_screen(grid_with(rows, cols, bytes).screen())
    }

    fn shown(kept: &Kept) -> Vec<String> {
        read(&kept.screen_text())
    }

    /// The last screen `d`, `e` and `f` with the history of all from `a` on.
    fn with_history() -> Kept {
        let mut kept = kept(3, 4, b"d\r\ne\r\nf");
        kept.take_up(letters(), 0);
        kept
    }

    fn letters() -> Arc<History> {
        let rows = ["a", "b", "c", "d", "e", "f"].map(|row| (row, false));
        Arc::new(history(4, &rows))
    }

    #[test]
    fn a_smaller_pane_shows_the_bottom_and_takes_nothing_away() {
        let mut kept = kept(3, 4, b"1\r\n2\r\n3");
        kept.resize(2, 4);
        assert_eq!(shown(&kept), ["2", "3"]);
        kept.scroll(Scroll::Top);
        assert_eq!(shown(&kept), ["1", "2"]);
        kept.resize(3, 4);
        assert_eq!(shown(&kept), ["1", "2", "3"]);
        assert!(kept.shows_last_screen());
    }

    #[test]
    fn a_narrower_pane_breaks_the_lines_and_a_wider_one_joins_them_again() {
        let mut kept = kept(2, 4, b"abcd\r\nxy");
        kept.resize(2, 2);
        assert_eq!(shown(&kept), ["cd", "xy"]);
        kept.resize(3, 2);
        assert_eq!(shown(&kept), ["ab", "cd", "xy"]);
        kept.resize(2, 4);
        assert_eq!(shown(&kept), ["abcd", "xy"]);
    }

    #[test]
    fn a_smaller_pane_loses_the_empty_rows_under_the_text_first() {
        let mut kept = kept(4, 4, b"1\r\n2");
        kept.resize(2, 4);
        assert_eq!(shown(&kept), ["1", "2"]);
        kept.resize(4, 4);
        assert_eq!(shown(&kept), ["1", "2", "", ""]);
        kept.resize(6, 4);
        assert_eq!(shown(&kept), ["1", "2", "", "", "", ""]);
    }

    #[test]
    fn what_a_smaller_pane_hides_can_be_scrolled_to() {
        let mut kept = kept(5, 4, b"a\r\nb\r\nc\r\nd\r\ne");
        kept.resize(2, 4);
        kept.scroll(Scroll::StepUp);
        assert_eq!(shown(&kept), ["c", "d"]);
        kept.scroll_lines(9);
        assert_eq!(shown(&kept), ["a", "b"]);
        kept.scroll_lines(-1);
        assert_eq!(shown(&kept), ["b", "c"]);
        kept.scroll(Scroll::Bottom);
        assert_eq!(shown(&kept), ["d", "e"]);
    }

    #[test]
    fn the_rows_above_the_last_screen_can_be_scrolled_to_once_the_history_is_there() {
        let kept = with_history();
        assert_eq!(shown(&kept), ["d", "e", "f"]);
        assert!(kept.shows_last_screen());
        kept.scroll(Scroll::StepUp);
        assert_eq!(shown(&kept), ["c", "d", "e"]);
        assert!(!kept.shows_last_screen());
        kept.scroll_lines(9);
        assert_eq!(shown(&kept), ["a", "b", "c"]);
        kept.scroll_lines(-1);
        assert_eq!(shown(&kept), ["b", "c", "d"]);
        kept.scroll(Scroll::Bottom);
        assert!(kept.shows_last_screen());
    }

    #[test]
    fn a_taller_pane_shows_more_of_the_history() {
        let mut kept = with_history();
        kept.resize(5, 4);
        assert_eq!(shown(&kept), ["b", "c", "d", "e", "f"]);
        kept.resize(8, 4);
        assert_eq!(shown(&kept), ["a", "b", "c", "d", "e", "f", "", ""]);
    }

    #[test]
    fn the_history_leaves_a_terminal_that_was_scrolled_back_where_it_is() {
        let mut kept = kept(2, 4, b"b\r\nc");
        kept.take_up(letters(), 3);
        assert_eq!(shown(&kept), ["b", "c"]);
        assert_eq!(kept.below(), 3);
        assert!(kept.shows_last_screen());
        kept.scroll(Scroll::Bottom);
        assert_eq!(shown(&kept), ["e", "f"]);
        assert!(!kept.shows_last_screen());
    }

    #[test]
    fn the_history_leaves_in_view_what_a_smaller_pane_was_scrolled_to() {
        let mut kept = kept(3, 4, b"d\r\ne\r\nf");
        kept.resize(2, 4);
        kept.scroll(Scroll::StepUp);
        kept.take_up(letters(), 0);
        assert_eq!(shown(&kept), ["d", "e"]);
    }

    #[test]
    fn another_size_leaves_the_bottom_of_the_view_where_it_was_scrolled_to() {
        let mut kept = with_history();
        kept.scroll(Scroll::StepUp);
        kept.resize(2, 4);
        assert_eq!(shown(&kept), ["d", "e"]);
        kept.resize(4, 9);
        assert_eq!(shown(&kept), ["b", "c", "d", "e"]);
    }

    #[test]
    fn another_width_leaves_the_text_at_the_bottom_of_the_view_there() {
        let rows = [("abcd", false), ("efgh", true), ("ijkl", true)];
        let mut kept = kept(1, 4, b"ijkl");
        kept.take_up(Arc::new(history(4, &rows)), 0);
        kept.scroll_lines(1);
        for (cols, text) in [
            (8, "abcdefgh"),
            (2, "gh"),
            (4, "efgh"),
            (99, "abcdefghijkl"),
        ] {
            kept.resize(1, cols);
            assert_eq!(shown(&kept), [text], "{cols}");
        }
    }

    #[test]
    fn another_width_leaves_wide_text_at_the_bottom_of_the_view_there() {
        let red = |text: &str| format!("\x1b[41m{text}\x1b[0m");
        let rows = [red("あい "), red("うえ "), red("お")];
        let rows = [(&*rows[0], false), (&*rows[1], true), (&*rows[2], true)];
        let mut kept = kept(1, 5, "お".as_bytes());
        kept.take_up(Arc::new(history(5, &rows)), 0);
        kept.scroll_lines(1);
        for (cols, text) in [(9, "あいうえ"), (3, "え"), (7, "えお")] {
            kept.resize(1, cols);
            assert_eq!(shown(&kept), [text], "{cols}");
        }
    }

    #[test]
    fn the_history_leaves_in_view_what_a_narrower_pane_shows_of_the_last_screen() {
        let mut kept = kept(2, 8, b"abcdefgh\r\nijklmnop");
        kept.resize(2, 4);
        assert_eq!(shown(&kept), ["ijkl", "mnop"]);
        let rows = [("0", false), ("abcdefgh", false), ("ijklmnop", false)];
        kept.take_up(Arc::new(history(8, &rows)), 0);
        assert_eq!(shown(&kept), ["ijkl", "mnop"]);
    }

    #[test]
    fn a_view_that_ends_in_empty_rows_goes_to_the_bottom_when_those_go() {
        let mut kept = kept(3, 4, b"d");
        let rows = ["a", "b", "c", "d", "", ""].map(|row| (row, false));
        kept.take_up(Arc::new(history(4, &rows)), 0);
        assert_eq!(shown(&kept), ["d", "", ""]);
        kept.scroll(Scroll::StepUp);
        kept.resize(1, 4);
        assert_eq!(shown(&kept), ["d"]);
        kept.resize(3, 4);
        assert_eq!(shown(&kept), ["d", "", ""]);
    }

    /// What copy mode has on screen once it goes on over `history` as the daemon has it, and how many rows lie above that.
    fn read_over(kept: &Kept, history: &History) -> (Vec<String>, usize) {
        let mut mode = CopyMode::new(kept.screen_text());
        let rows = beyond(kept.rows(), history);
        mode.widen(rows.text(), kept.below());
        (
            read(&rows.screen_text(mode.top(), kept.height())),
            mode.top(),
        )
    }

    #[test]
    fn copy_mode_reads_on_above_the_last_screen_in_what_the_daemon_still_has() {
        let last = kept(3, 4, b"d\r\ne\r\nf");
        assert_eq!(read_over(&last, &letters()), (shown(&last), 3));
    }

    #[test]
    fn copy_mode_finds_its_place_in_a_pane_of_another_size_than_the_last_screen() {
        for (height, cols) in [(2, 4), (5, 4), (9, 4), (2, 2), (6, 2), (3, 9)] {
            let mut last = kept(3, 4, b"cccc\r\ndddd\r\ne");
            last.resize(height, cols);
            let rows = ["aaaa", "bbbb", "cccc", "dddd", "e"].map(|row| (row, false));
            let (text, above) = read_over(&last, &history(4, &rows));
            assert_eq!(text, shown(&last), "{height} by {cols}");
            let missing = history(4, &rows[..2]).laid_out(cols).len();
            assert_eq!(above, missing + last.top(), "{height} by {cols}");
        }
    }

    #[test]
    fn copy_mode_keeps_to_the_last_screen_when_the_daemon_has_less() {
        let last = kept(3, 4, b"1\r\n2\r\n3");
        let less = history(4, &[("3", false)]);
        assert_eq!(read_over(&last, &less), (shown(&last), 0));
    }

    #[test]
    fn nothing_more_is_asked_for_once_the_history_is_there() {
        assert_eq!(kept(3, 4, b"d\r\ne\r\nf").asks_for(), Some(4));
        assert_eq!(with_history().asks_for(), None);
    }

    #[test]
    fn a_history_without_any_rows_is_left_out() {
        let mut kept = kept(3, 4, b"1\r\n2\r\n3");
        kept.take_up(Arc::new(History::default()), 0);
        assert_eq!(shown(&kept), ["1", "2", "3"]);
    }

    #[test]
    fn a_history_that_went_on_past_the_screen_is_shown_to_its_end() {
        for under in [0, 1, 9] {
            let mut kept = kept(2, 4, b"b\r\nc");
            kept.take_up(letters(), under);
            assert_eq!(shown(&kept), ["e", "f"], "{under}");
            assert!(!kept.shows_last_screen(), "{under}");
            kept.scroll(Scroll::StepUp);
            assert_eq!(shown(&kept), ["d", "e"], "{under}");
        }
    }

    #[test]
    fn a_history_that_went_on_is_shown_even_when_it_is_shorter_than_the_screen() {
        let mut kept = kept(8, 4, b"a\r\nb");
        kept.take_up(letters(), 0);
        assert_eq!(shown(&kept), ["a", "b", "c", "d", "e", "f", "", ""]);
        assert!(!kept.shows_last_screen());
    }

    #[test]
    fn a_history_shorter_than_the_screen_may_end_in_it_all_the_same() {
        let mut kept = kept(8, 4, b"a\r\nb\r\nc\r\nd\r\ne\r\nf");
        kept.take_up(letters(), 0);
        assert!(kept.shows_last_screen());
    }

    #[test]
    fn the_empty_rows_that_end_a_history_that_went_on_leave_its_text_in_view() {
        let rows = ["a", "b", "c", "", "", ""].map(|row| (row, false));
        let mut kept = kept(2, 4, b"a\r\nb");
        kept.take_up(Arc::new(history(4, &rows)), 0);
        assert_eq!(shown(&kept), ["b", "c"]);
        kept.resize(3, 4);
        assert_eq!(shown(&kept), ["a", "b", "c"]);
    }

    #[test]
    fn rows_cut_off_at_the_edge_of_the_screen_are_not_those_of_the_history() {
        let mut kept = kept(2, 4, b"abcd\r\nxyz");
        let rows = [("abcdef", false), ("xyz", false)];
        kept.take_up(Arc::new(history(4, &rows)), 0);
        assert_eq!(shown(&kept), ["ef", "xyz"]);
        assert!(!kept.shows_last_screen());
    }

    #[test]
    fn the_cursor_to_read_with_starts_on_the_last_text_in_view() {
        assert_eq!(kept(4, 4, b"1\r\n2").screen_text().cursor.row, 1);
    }
}
