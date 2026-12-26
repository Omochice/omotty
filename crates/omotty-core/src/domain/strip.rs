use crate::domain::axis::{Axis, Step};

/// How much of the viewport a column takes along the strip, kept as a preset rather than in points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Share {
    OneThird,
    Half,
    TwoThirds,
    Full,
}

/// The space between neighbouring columns and around the edges of the viewport, in logical points.
const GAP: f32 = 6.0;

/// The narrowest a column gets in a strip that runs to the right, however small the viewport is, in logical points.
const MIN_WIDTH: f32 = 450.0;

/// The shortest a column gets in a strip that runs down, however small the viewport is, in logical points.
// Fifteen rows of the default font, and less than `MIN_WIDTH`, as a terminal is of use with few rows sooner than with few characters to a row.
const MIN_HEIGHT: f32 = 240.0;

impl Share {
    /// The length of the column along `axis` for a viewport that is `viewport` long along it, both in logical points.
    pub fn points(self, axis: Axis, viewport: f32) -> f32 {
        let (numerator, denominator) = self.fraction();
        let shortest = match axis {
            Axis::Horizontal => MIN_WIDTH,
            Axis::Vertical => MIN_HEIGHT,
        };
        ((viewport - GAP) * numerator / denominator - GAP).max(shortest)
    }

    // Multiplying before dividing keeps the presets exact in f32, which a stored 1.0 / 3.0 would not.
    fn fraction(self) -> (f32, f32) {
        match self {
            Share::OneThird => (1.0, 3.0),
            Share::Half => (1.0, 2.0),
            Share::TwoThirds => (2.0, 3.0),
            Share::Full => (1.0, 1.0),
        }
    }

    fn next(self) -> Self {
        match self {
            Share::OneThird => Share::Half,
            Share::Half => Share::TwoThirds,
            Share::TwoThirds => Share::Full,
            Share::Full => Share::OneThird,
        }
    }
}

/// One column of the strip and the content it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Column<T> {
    /// The pane content shown in the column.
    pub item: T,
    /// The preset the column is sized from.
    pub share: Share,
}

/// The size of the part of the window that shows the strip, in logical points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

impl Viewport {
    fn along(self, axis: Axis) -> f32 {
        match axis {
            Axis::Horizontal => self.width,
            Axis::Vertical => self.height,
        }
    }

    fn across(self, axis: Axis) -> f32 {
        match axis {
            Axis::Horizontal => self.height,
            Axis::Vertical => self.width,
        }
    }
}

/// Where a column sits in the strip's content, in logical points from the content's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// The left edge of the column.
    pub left: f32,
    /// The top edge of the column.
    pub top: f32,
    /// How far the column extends right of `left`.
    pub width: f32,
    /// How far the column extends below `top`.
    pub height: f32,
}

/// What a column takes up along the strip, in logical points.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: f32,
    length: f32,
}

impl Span {
    /// The place of the column in a strip along `axis` that is `breadth` across.
    fn placed(self, axis: Axis, breadth: f32) -> Placement {
        match axis {
            Axis::Horizontal => Placement {
                left: self.start,
                top: GAP,
                width: self.length,
                height: breadth,
            },
            Axis::Vertical => Placement {
                left: GAP,
                top: self.start,
                width: breadth,
                height: self.length,
            },
        }
    }
}

/// Columns one after another that scroll along the line they are on, with one column focused.
#[derive(Debug, Clone)]
pub struct Strip<T> {
    columns: Vec<Column<T>>,
    focused: usize,
}

impl<T> Strip<T> {
    /// Creates a strip holding `item` in a single focused column.
    pub fn new(item: T) -> Self {
        Self {
            columns: vec![Column {
                item,
                share: Share::Half,
            }],
            focused: 0,
        }
    }

    /// A strip of `columns` with the one at `focused` focused, or the last one when there is no such column.
    pub fn of(columns: Vec<Column<T>>, focused: usize) -> Self {
        let focused = focused.min(columns.len().saturating_sub(1));
        Self { columns, focused }
    }

    /// Takes the strip apart into its columns, in strip order.
    pub fn into_columns(self) -> Vec<Column<T>> {
        self.columns
    }

    /// The number of columns.
    pub fn len(&self) -> usize {
        self.columns.len()
    }

    /// Whether the strip has no columns left.
    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    /// The position of the focused column, counted from the start of the strip.
    pub fn focused_index(&self) -> usize {
        self.focused
    }

    /// The item in the focused column, or `None` once the strip is empty.
    pub fn focused(&self) -> Option<&T> {
        self.columns.get(self.focused).map(|column| &column.item)
    }

    /// The item in the focused column for changing it, or `None` once the strip is empty.
    pub fn focused_mut(&mut self) -> Option<&mut T> {
        self.columns
            .get_mut(self.focused)
            .map(|column| &mut column.item)
    }

    /// The columns in strip order.
    pub fn columns(&self) -> &[Column<T>] {
        &self.columns
    }

    /// The items in strip order.
    pub fn items(&self) -> impl Iterator<Item = &T> {
        self.columns.iter().map(|column| &column.item)
    }

    /// The items in strip order, for changing them in place.
    pub fn items_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.columns.iter_mut().map(|column| &mut column.item)
    }

    /// Adds `item` in a column of half the viewport after the focused one and focuses it.
    pub fn open(&mut self, item: T) {
        let column = Column {
            item,
            share: Share::Half,
        };
        self.focused = self.insert(self.focused + 1, column);
    }

    /// Adds `item` in a column of half the viewport after the one at `index`, keeping focus on the item that had it.
    ///
    /// An `index` past the last column adds `item` at the end.
    pub fn open_after(&mut self, index: usize, item: T) {
        let column = Column {
            item,
            share: Share::Half,
        };
        self.insert(index.saturating_add(1), column);
    }

    /// Puts `column` at `index`, keeping focus on the item that had it, and tells where it went.
    ///
    /// An `index` past the last column puts it at the end.
    pub fn insert(&mut self, index: usize, column: Column<T>) -> usize {
        let index = index.min(self.columns.len());
        // An empty strip has no item to keep the focus on, so the new one takes it.
        if index <= self.focused && !self.columns.is_empty() {
            self.focused += 1;
        }
        self.columns.insert(index, column);
        index
    }

    /// Focuses the column one `step` away, staying put at the ends of the strip, and tells whether there was one.
    pub fn focus_neighbour(&mut self, step: Step) -> bool {
        let neighbour = self.neighbour(step);
        self.focused = neighbour.unwrap_or(self.focused);
        neighbour.is_some()
    }

    /// Focuses the column at `index`, staying put when there is no such column.
    pub fn focus(&mut self, index: usize) {
        if index < self.columns.len() {
            self.focused = index;
        }
    }

    /// Closes the focused column, handing back its item, and focuses the column that takes its place, or else the new last one.
    pub fn close_focused(&mut self) -> Option<T> {
        self.close(self.focused)
    }

    /// Closes the column at `index`, handing back its item and keeping focus on the item that had it when another column goes.
    ///
    /// An `index` past the last column closes nothing.
    pub fn close(&mut self, index: usize) -> Option<T> {
        let closed = (index < self.columns.len()).then(|| self.columns.remove(index).item);
        if closed.is_some() && index < self.focused {
            self.focused -= 1;
        }
        self.focused = self.focused.min(self.columns.len().saturating_sub(1));
        closed
    }

    /// Swaps the focused column with the one a `step` away, keeping it focused and staying put at the ends of the strip, and tells whether there was one.
    pub fn move_focused(&mut self, step: Step) -> bool {
        let neighbour = self.neighbour(step);
        if let Some(neighbour) = neighbour {
            self.columns.swap(self.focused, neighbour);
            self.focused = neighbour;
        }
        neighbour.is_some()
    }

    /// The position of the column one `step` away from the focused one, unless the strip ends there.
    fn neighbour(&self, step: Step) -> Option<usize> {
        match step {
            Step::Back => self.focused.checked_sub(1),
            Step::Forward => Some(self.focused + 1).filter(|&next| next < self.columns.len()),
        }
    }

    /// Gives the focused column the next preset, wrapping from the full viewport back to a third.
    pub fn cycle_share(&mut self) {
        if let Some(column) = self.columns.get_mut(self.focused) {
            column.share = column.share.next();
        }
    }

    /// Places the columns one after another along `axis`, each filling `viewport` across it, in strip order.
    pub fn layout(&self, axis: Axis, viewport: Viewport) -> Vec<Placement> {
        let breadth = (viewport.across(axis) - 2.0 * GAP).max(0.0);
        let (spans, _) = self.spans(axis, viewport.along(axis));
        spans
            .into_iter()
            .map(|span| span.placed(axis, breadth))
            .collect()
    }

    /// What each column takes up along `axis` in a viewport that is `viewport` long, and the length of the content.
    fn spans(&self, axis: Axis, viewport: f32) -> (Vec<Span>, f32) {
        let mut start = GAP;
        let spans = self
            .columns
            .iter()
            .map(|column| {
                let length = column.share.points(axis, viewport);
                let span = Span { start, length };
                start += length + GAP;
                span
            })
            .collect();
        (spans, start)
    }

    /// How far the content is scrolled along `axis` so that the focused column is in view, in logical points.
    ///
    /// `previous` is the offset currently shown, which is kept whenever it already shows the focused column so that the view does not jump.
    pub fn view_offset(&self, previous: f32, axis: Axis, viewport: Viewport) -> f32 {
        let viewport = viewport.along(axis);
        let (spans, content_length) = self.spans(axis, viewport);
        if content_length <= viewport {
            return 0.0;
        }
        let Some(&Span { start, length }) = spans.get(self.focused) else {
            return 0.0;
        };
        let offset = if length > viewport - 2.0 * GAP {
            start - GAP
        } else {
            let padding = ((viewport - length) / 2.0).clamp(0.0, GAP);
            let at_the_start = start - padding;
            let at_the_end = start + length + padding - viewport;
            if at_the_start >= previous && at_the_end <= previous {
                previous
            } else if (at_the_start - previous).abs() <= (at_the_end - previous).abs() {
                at_the_start
            } else {
                at_the_end
            }
        };
        offset.min(content_length - viewport).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_strip_has_one_focused_column_of_half_the_viewport() {
        let strip = Strip::new("shell");
        assert_eq!(strip.len(), 1);
        assert_eq!(strip.focused_index(), 0);
        assert_eq!(strip.focused(), Some(&"shell"));
        assert_eq!(strip.columns()[0].share, Share::Half);
    }

    #[test]
    fn the_focused_item_can_be_changed_in_place() {
        let mut strip = Strip::new(1);
        strip.open(2);
        if let Some(item) = strip.focused_mut() {
            *item = 20;
        }
        assert_eq!(strip.items().copied().collect::<Vec<_>>(), [1, 20]);
    }

    #[test]
    fn every_item_can_be_changed_in_place_keeping_order_and_focus() {
        let mut strip = Strip::new(1);
        strip.open(2);
        strip.open(3);
        strip.focus_neighbour(Step::Back);
        for item in strip.items_mut() {
            *item *= 10;
        }
        assert_eq!(strip.items().copied().collect::<Vec<_>>(), [10, 20, 30]);
        assert_eq!(strip.focused(), Some(&20));
    }

    #[test]
    fn opening_focuses_a_new_column_of_half_the_viewport_after_the_focused_one() {
        let mut strip = Strip::new("a");
        strip.open("b");
        assert_eq!(strip.items().copied().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(strip.focused(), Some(&"b"));
        assert_eq!(strip.columns()[1].share, Share::Half);
    }

    #[test]
    fn opening_after_a_column_keeps_focus_on_the_same_item() {
        for (index, items) in [
            (0, ["a", "new", "b", "c"]),
            (1, ["a", "b", "new", "c"]),
            (2, ["a", "b", "c", "new"]),
            (9, ["a", "b", "c", "new"]),
        ] {
            let mut strip = strip_of(&["a", "b", "c"]);
            strip.focus(1);
            strip.open_after(index, "new");
            assert_eq!(items_of(&strip), items);
            assert_eq!(strip.focused(), Some(&"b"), "after {index}");
        }
    }

    #[test]
    fn a_strip_made_of_columns_focuses_the_last_when_there_is_none_to_focus() {
        let columns = strip_of(&["a", "b"]).into_columns();
        for (wanted, focused) in [(0, 0), (1, 1), (7, 1)] {
            let strip = Strip::of(columns.clone(), wanted);
            assert_eq!(strip.focused_index(), focused);
        }
        assert_eq!(Strip::<&str>::of(Vec::new(), 3).focused(), None);
    }

    #[test]
    fn a_column_goes_where_it_is_put_with_its_share_and_keeps_focus_on_the_same_item() {
        for (index, at, items) in [
            (0, 0, ["new", "a", "b"]),
            (1, 1, ["a", "new", "b"]),
            (2, 2, ["a", "b", "new"]),
            (9, 2, ["a", "b", "new"]),
        ] {
            let mut strip = strip_of(&["a", "b"]);
            let column = Column {
                item: "new",
                share: Share::Full,
            };
            assert_eq!(strip.insert(index, column), at);
            assert_eq!(items_of(&strip), items);
            assert_eq!(strip.columns()[at].share, Share::Full);
            assert_eq!(strip.focused(), Some(&"b"), "at {index}");
        }
    }

    fn strip_of(items: &[&'static str]) -> Strip<&'static str> {
        let mut strip = Strip::new(items[0]);
        for &item in &items[1..] {
            strip.open(item);
        }
        strip
    }

    #[test]
    fn focus_moves_between_neighbours_and_stops_at_the_edges() {
        let mut strip = strip_of(&["a", "b", "c"]);
        strip.focus_neighbour(Step::Back);
        assert_eq!(strip.focused(), Some(&"b"));
        strip.focus_neighbour(Step::Back);
        strip.focus_neighbour(Step::Back);
        assert_eq!(strip.focused(), Some(&"a"));
        strip.focus_neighbour(Step::Forward);
        assert_eq!(strip.focused(), Some(&"b"));
        strip.focus_neighbour(Step::Forward);
        strip.focus_neighbour(Step::Forward);
        assert_eq!(strip.focused(), Some(&"c"));
    }

    #[test]
    fn focus_jumps_to_a_column_by_index_and_ignores_one_past_the_end() {
        let mut strip = strip_of(&["a", "b", "c"]);
        strip.focus(0);
        assert_eq!(strip.focused(), Some(&"a"));
        strip.focus(3);
        assert_eq!(strip.focused(), Some(&"a"));
    }

    fn items_of(strip: &Strip<&'static str>) -> Vec<&'static str> {
        strip.items().copied().collect()
    }

    #[test]
    fn opening_inserts_after_the_focused_column_not_at_the_end() {
        let mut strip = strip_of(&["a", "b"]);
        strip.focus_neighbour(Step::Back);
        strip.open("c");
        assert_eq!(items_of(&strip), ["a", "c", "b"]);
        assert_eq!(strip.focused(), Some(&"c"));
    }

    #[test]
    fn closing_the_focused_column_focuses_the_one_after_it_or_else_the_last() {
        let mut strip = strip_of(&["a", "b", "c"]);
        strip.focus_neighbour(Step::Back);
        assert_eq!(strip.close_focused(), Some("b"));
        assert_eq!(items_of(&strip), ["a", "c"]);
        assert_eq!(strip.focused(), Some(&"c"));
        assert_eq!(strip.close_focused(), Some("c"));
        assert_eq!(items_of(&strip), ["a"]);
        assert_eq!(strip.focused(), Some(&"a"));
    }

    #[test]
    fn closing_the_last_column_leaves_the_strip_empty() {
        let mut strip = Strip::new("a");
        assert_eq!(strip.close_focused(), Some("a"));
        assert!(strip.is_empty());
        assert_eq!(strip.focused(), None);
        assert_eq!(strip.close_focused(), None);
    }

    #[test]
    fn closing_another_column_keeps_focus_on_the_same_item() {
        let mut strip = strip_of(&["a", "b", "c"]);
        assert_eq!(strip.close(0), Some("a"));
        assert_eq!(items_of(&strip), ["b", "c"]);
        assert_eq!(strip.focused(), Some(&"c"));
        strip.focus_neighbour(Step::Back);
        assert_eq!(strip.close(1), Some("c"));
        assert_eq!(items_of(&strip), ["b"]);
        assert_eq!(strip.focused(), Some(&"b"));
        assert_eq!(strip.close(5), None);
        assert_eq!(items_of(&strip), ["b"]);
        assert_eq!(strip.close(0), Some("b"));
        assert!(strip.is_empty());
    }

    #[test]
    fn moving_swaps_the_focused_column_with_its_neighbour_and_stops_at_the_edges() {
        let mut strip = strip_of(&["a", "b", "c"]);
        strip.move_focused(Step::Back);
        assert_eq!(items_of(&strip), ["a", "c", "b"]);
        assert_eq!(strip.focused(), Some(&"c"));
        strip.move_focused(Step::Back);
        strip.move_focused(Step::Back);
        assert_eq!(items_of(&strip), ["c", "a", "b"]);
        assert_eq!(strip.focused(), Some(&"c"));
        strip.move_focused(Step::Forward);
        assert_eq!(items_of(&strip), ["a", "c", "b"]);
        strip.move_focused(Step::Forward);
        strip.move_focused(Step::Forward);
        assert_eq!(items_of(&strip), ["a", "b", "c"]);
        assert_eq!(strip.focused(), Some(&"c"));
    }

    #[test]
    fn cycling_steps_the_focused_column_through_the_presets() {
        let mut strip = strip_of(&["a", "b"]);
        let mut shares = Vec::new();
        for _ in 0..4 {
            strip.cycle_share();
            shares.push(strip.columns()[1].share);
        }
        assert_eq!(
            shares,
            [Share::TwoThirds, Share::Full, Share::OneThird, Share::Half]
        );
        assert_eq!(strip.columns()[0].share, Share::Half);
    }

    #[test]
    fn presets_leave_a_gap_between_columns_and_at_the_edges() {
        assert_eq!(Share::OneThird.points(Axis::Horizontal, 1806.0), 594.0);
        assert_eq!(Share::Half.points(Axis::Horizontal, 1806.0), 894.0);
        assert_eq!(Share::TwoThirds.points(Axis::Horizontal, 1806.0), 1194.0);
        assert_eq!(Share::Full.points(Axis::Horizontal, 1806.0), 1794.0);
    }

    #[test]
    fn a_narrow_viewport_does_not_shrink_columns_below_the_minimum() {
        assert_eq!(Share::OneThird.points(Axis::Horizontal, 900.0), MIN_WIDTH);
        assert_eq!(Share::Half.points(Axis::Horizontal, 900.0), MIN_WIDTH);
        assert_eq!(Share::TwoThirds.points(Axis::Horizontal, 900.0), 590.0);
    }

    #[test]
    fn a_low_viewport_does_not_shrink_columns_below_the_minimum() {
        assert_eq!(Share::OneThird.points(Axis::Vertical, 480.0), MIN_HEIGHT);
        assert_eq!(Share::Half.points(Axis::Vertical, 480.0), MIN_HEIGHT);
        assert_eq!(Share::TwoThirds.points(Axis::Vertical, 480.0), 310.0);
    }

    /// A viewport `width` points wide, with 800 points of height for the columns.
    fn wide(width: f32) -> Viewport {
        Viewport {
            width,
            height: 812.0,
        }
    }

    /// A viewport `height` points high, with 800 points of width for the columns.
    fn tall(height: f32) -> Viewport {
        Viewport {
            width: 812.0,
            height,
        }
    }

    #[test]
    fn columns_along_a_horizontal_strip_stand_side_by_side_with_a_gap_around_each() {
        let strip = strip_of(&["a", "b", "c"]);
        let at = |left| Placement {
            left,
            top: 6.0,
            width: 894.0,
            height: 800.0,
        };
        assert_eq!(
            strip.layout(Axis::Horizontal, wide(1806.0)),
            [at(6.0), at(906.0), at(1806.0)]
        );
    }

    #[test]
    fn columns_along_a_vertical_strip_lie_below_one_another_with_a_gap_around_each() {
        let mut strip = strip_of(&["a", "b", "c"]);
        strip.cycle_share();
        let at = |top, height| Placement {
            left: 6.0,
            top,
            width: 800.0,
            height,
        };
        assert_eq!(
            strip.layout(Axis::Vertical, tall(1806.0)),
            [at(6.0, 894.0), at(906.0, 894.0), at(1806.0, 1194.0)]
        );
    }

    #[test]
    fn a_viewport_smaller_than_the_gaps_leaves_nothing_of_the_columns_across_the_strip() {
        let strip = strip_of(&["a"]);
        let flat = Viewport {
            width: 1806.0,
            height: 10.0,
        };
        let layout = strip.layout(Axis::Horizontal, flat);
        assert_eq!(layout[0].height, 0.0);
    }

    #[test]
    fn a_vertical_strip_scrolls_by_the_height_of_the_viewport() {
        let mut strip = strip_of(&["a", "b", "c"]);
        let offset =
            |strip: &Strip<_>, previous| strip.view_offset(previous, Axis::Vertical, tall(1806.0));
        assert_eq!(offset(&strip, 0.0), 900.0);
        assert_eq!(offset(&strip, 900.0), 900.0);
        strip.focus(0);
        assert_eq!(offset(&strip, 900.0), 0.0);
    }

    #[test]
    fn content_that_fits_the_viewport_is_not_scrolled() {
        let strip = strip_of(&["a", "b"]);
        assert_eq!(
            strip.view_offset(100.0, Axis::Horizontal, wide(1806.0)),
            0.0
        );
    }

    #[test]
    fn a_hidden_focused_column_is_scrolled_to_the_nearer_edge_of_the_viewport() {
        let mut strip = strip_of(&["a", "b", "c"]);
        assert_eq!(
            strip.view_offset(0.0, Axis::Horizontal, wide(1806.0)),
            900.0
        );
        strip.focus_neighbour(Step::Back);
        strip.focus_neighbour(Step::Back);
        assert_eq!(
            strip.view_offset(900.0, Axis::Horizontal, wide(1806.0)),
            0.0
        );
    }

    #[test]
    fn a_focused_column_already_in_view_keeps_the_offset() {
        let mut strip = strip_of(&["a", "b", "c", "d"]);
        strip.focus_neighbour(Step::Back);
        strip.focus_neighbour(Step::Back);
        assert_eq!(
            strip.view_offset(600.0, Axis::Horizontal, wide(1806.0)),
            600.0
        );
    }

    #[test]
    fn a_focused_column_longer_than_the_viewport_shows_its_start() {
        let strip = strip_of(&["a", "b"]);
        assert_eq!(
            strip.view_offset(518.0, Axis::Horizontal, wide(400.0)),
            456.0
        );
    }

    #[test]
    fn a_stale_offset_never_scrolls_past_the_content() {
        let mut strip = strip_of(&["a", "b", "c"]);
        assert_eq!(
            strip.view_offset(5000.0, Axis::Horizontal, wide(1806.0)),
            900.0
        );
        assert_eq!(
            strip.view_offset(1000.0, Axis::Horizontal, wide(1806.0)),
            900.0
        );
        strip.focus_neighbour(Step::Back);
        strip.focus_neighbour(Step::Back);
        assert_eq!(
            strip.view_offset(-100.0, Axis::Horizontal, wide(1806.0)),
            0.0
        );
    }
}
