//! What a terminal goes on with once its session tells nothing more.

use std::cell::Cell;
use std::sync::Arc;

use felis_grid::{Grid, ScreenBuffer};
use omotty_core::domain::screen_text::ScreenText;
use omotty_core::domain::scroll::{Distance, Scroll};

use crate::history::History;

/// The rows of the last screen of a session, and which of them are in view.
///
/// The size of the pane says how much is in view, and takes none of it away.
pub struct Kept {
    /// The rows as the session left them, for every other width to be laid out from.
    source: Arc<History>,
    /// How many rows and columns the last screen had.
    screen: (u16, u16),
    /// The rows laid out for the pane, never fewer than it is high.
    rows: Arc<History>,
    height: u16,
    /// How many of the rows lie under those in view.
    below: Cell<usize>,
}

impl Kept {
    /// Goes on with `screen` alone, all of it in view.
    pub(crate) fn last_screen(screen: &ScreenBuffer) -> Self {
        let source = Arc::new(History::of_screen(screen));
        Self {
            rows: Arc::clone(&source),
            source,
            screen: (screen.rows(), screen.cols()),
            height: screen.rows(),
            below: Cell::new(0),
        }
    }

    /// Shows as much as fits a pane of `height` rows and `cols` columns, going on from what is at the bottom of the view.
    pub(crate) fn resize(&mut self, height: u16, cols: u16) {
        let below = self.below.get();
        // At the bottom it stays there, whatever becomes of the empty rows that end it.
        let last = (below > 0).then(|| self.rows.place_of(self.rows.len() - 1 - below));
        self.height = height;
        if cols != self.rows.cols() {
            self.rows = Arc::new(self.source.laid_out(cols));
        }
        self.fill();
        self.put_below(last.map_or(0, |last| {
            (self.rows.len() - 1).saturating_sub(self.rows.row_at(last))
        }));
    }

    /// Ends the rows with as many empty ones as the pane has room for under the text, as far as the last screen had them.
    fn fill(&mut self) {
        let written = self.rows.written();
        let empty = self.source.len() - self.source.written();
        let screen_from = self.source.len() - usize::from(self.screen.0);
        let screen_from = self.rows.row_at(self.source.place_of(screen_from));
        let height = usize::from(self.height);
        let len = (screen_from + height)
            .min(written + empty)
            .max(written)
            .max(height);
        Arc::make_mut(&mut self.rows).set_len(len);
    }

    fn put_below(&self, below: usize) {
        self.below
            .set(below.min(self.rows.len() - usize::from(self.height)));
    }

    /// Scrolls through the rows, whose bottom is that of the last screen.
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

    /// The rows laid out for the pane, from the top.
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
        (self.height, self.rows.cols()) == self.screen && self.below.get() == 0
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::read;
    use crate::screen_text::tests::grid_with;

    fn kept(rows: u16, cols: u16, bytes: &[u8]) -> Kept {
        Kept::last_screen(grid_with(rows, cols, bytes).screen())
    }

    fn shown(kept: &Kept) -> Vec<String> {
        read(&kept.screen_text())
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
    fn another_size_leaves_the_bottom_of_the_view_where_it_was_scrolled_to() {
        let mut kept = kept(5, 4, b"a\r\nb\r\nc\r\nd\r\ne");
        kept.resize(3, 4);
        kept.scroll(Scroll::StepUp);
        kept.resize(2, 4);
        assert_eq!(shown(&kept), ["c", "d"]);
        kept.resize(4, 9);
        assert_eq!(shown(&kept), ["a", "b", "c", "d"]);
    }

    #[test]
    fn the_cursor_to_read_with_starts_on_the_last_text_in_view() {
        assert_eq!(kept(4, 4, b"1\r\n2").screen_text().cursor.row, 1);
    }
}
