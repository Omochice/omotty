/// How much of the viewport a column takes, kept as a preset rather than in points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    OneThird,
    Half,
    TwoThirds,
    Full,
}

/// The space between neighbouring columns and around the edges of the viewport, in logical points.
pub const GAP: f32 = 6.0;

/// The narrowest a column gets however small the viewport is, in logical points.
pub const MIN_WIDTH: f32 = 450.0;

impl Width {
    /// The column width in logical points for a viewport `viewport` points wide.
    pub fn points(self, viewport: f32) -> f32 {
        let (numerator, denominator) = self.fraction();
        ((viewport - GAP) * numerator / denominator - GAP).max(MIN_WIDTH)
    }

    // Multiplying before dividing keeps the presets exact in f32, which a stored 1.0 / 3.0 would not.
    fn fraction(self) -> (f32, f32) {
        match self {
            Width::OneThird => (1.0, 3.0),
            Width::Half => (1.0, 2.0),
            Width::TwoThirds => (2.0, 3.0),
            Width::Full => (1.0, 1.0),
        }
    }

    fn next(self) -> Self {
        match self {
            Width::OneThird => Width::Half,
            Width::Half => Width::TwoThirds,
            Width::TwoThirds => Width::Full,
            Width::Full => Width::OneThird,
        }
    }
}

/// One column of the strip and the content it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Column<T> {
    /// The pane content shown in the column.
    pub item: T,
    /// The preset the column is sized from.
    pub width: Width,
}

/// Where a column sits in the strip's content, in logical points from the content's left edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// The left edge of the column.
    pub x: f32,
    /// The width of the column with any minimum applied.
    pub width: f32,
}

/// The placement of every column for one viewport width.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// The placements from left to right, one per column.
    pub columns: Vec<Placement>,
    /// The width of the content including the gap after the last column, in logical points.
    pub content_width: f32,
}

/// A row of columns that scrolls horizontally, with one column focused.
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
                width: Width::Half,
            }],
            focused: 0,
        }
    }

    /// A strip of `columns` with the one at `focused` focused, or the last one when there is no such column.
    pub fn of(columns: Vec<Column<T>>, focused: usize) -> Self {
        let focused = focused.min(columns.len().saturating_sub(1));
        Self { columns, focused }
    }

    /// Takes the strip apart into its columns, from left to right.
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

    /// The position of the focused column, counted from the left.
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

    /// The columns from left to right.
    pub fn columns(&self) -> &[Column<T>] {
        &self.columns
    }

    /// The items from left to right.
    pub fn items(&self) -> impl Iterator<Item = &T> {
        self.columns.iter().map(|column| &column.item)
    }

    /// The items from left to right, for changing them in place.
    pub fn items_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.columns.iter_mut().map(|column| &mut column.item)
    }

    /// Adds `item` in a half-width column right of the focused one and focuses it.
    pub fn open(&mut self, item: T) {
        let column = Column {
            item,
            width: Width::Half,
        };
        self.focused = self.insert(self.focused + 1, column);
    }

    /// Adds `item` in a half-width column right of the one at `index`, keeping focus on the item that had it.
    ///
    /// An `index` past the last column adds `item` at the right end.
    pub fn open_right_of(&mut self, index: usize, item: T) {
        let column = Column {
            item,
            width: Width::Half,
        };
        self.insert(index.saturating_add(1), column);
    }

    /// Puts `column` at `index`, keeping focus on the item that had it, and tells where it went.
    ///
    /// An `index` past the last column puts it at the right end.
    pub fn insert(&mut self, index: usize, column: Column<T>) -> usize {
        let index = index.min(self.columns.len());
        // An empty strip has no item to keep the focus on, so the new one takes it.
        if index <= self.focused && !self.columns.is_empty() {
            self.focused += 1;
        }
        self.columns.insert(index, column);
        index
    }

    /// Focuses the column on the left, staying put at the first column.
    pub fn focus_left(&mut self) {
        self.focused = self.focused.saturating_sub(1);
    }

    /// Focuses the column on the right, staying put at the last column.
    pub fn focus_right(&mut self) {
        self.focused = (self.focused + 1).min(self.columns.len().saturating_sub(1));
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

    /// Swaps the focused column with its left neighbour, keeping it focused.
    pub fn move_left(&mut self) {
        if self.focused > 0 {
            self.columns.swap(self.focused, self.focused - 1);
            self.focused -= 1;
        }
    }

    /// Swaps the focused column with its right neighbour, keeping it focused.
    pub fn move_right(&mut self) {
        if self.focused + 1 < self.columns.len() {
            self.columns.swap(self.focused, self.focused + 1);
            self.focused += 1;
        }
    }

    /// Gives the focused column the next width preset, wrapping from full width back to a third.
    pub fn cycle_width(&mut self) {
        if let Some(column) = self.columns.get_mut(self.focused) {
            column.width = column.width.next();
        }
    }

    /// Places the columns side by side for a viewport `viewport` points wide.
    pub fn layout(&self, viewport: f32) -> Layout {
        let mut x = GAP;
        let columns = self
            .columns
            .iter()
            .map(|column| {
                let placement = Placement {
                    x,
                    width: column.width.points(viewport),
                };
                x += placement.width + GAP;
                placement
            })
            .collect();
        Layout {
            columns,
            content_width: x,
        }
    }

    /// How far the content is scrolled left so that the focused column is in view, in logical points.
    ///
    /// `previous` is the offset currently shown, which is kept whenever it already shows the focused column so that the view does not jump.
    pub fn view_offset(&self, previous: f32, viewport: f32) -> f32 {
        let layout = self.layout(viewport);
        if layout.content_width <= viewport {
            return 0.0;
        }
        let Some(column) = layout.columns.get(self.focused) else {
            return 0.0;
        };
        let offset = if column.width > viewport - 2.0 * GAP {
            column.x - GAP
        } else {
            let padding = ((viewport - column.width) / 2.0).clamp(0.0, GAP);
            let left_aligned = column.x - padding;
            let right_aligned = column.x + column.width + padding - viewport;
            if left_aligned >= previous && right_aligned <= previous {
                previous
            } else if (left_aligned - previous).abs() <= (right_aligned - previous).abs() {
                left_aligned
            } else {
                right_aligned
            }
        };
        offset.min(layout.content_width - viewport).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_strip_has_one_focused_half_width_column() {
        let strip = Strip::new("shell");
        assert_eq!(strip.len(), 1);
        assert_eq!(strip.focused_index(), 0);
        assert_eq!(strip.focused(), Some(&"shell"));
        assert_eq!(strip.columns()[0].width, Width::Half);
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
        strip.focus_left();
        for item in strip.items_mut() {
            *item *= 10;
        }
        assert_eq!(strip.items().copied().collect::<Vec<_>>(), [10, 20, 30]);
        assert_eq!(strip.focused(), Some(&20));
    }

    #[test]
    fn opening_focuses_a_new_half_width_column_on_the_right() {
        let mut strip = Strip::new("a");
        strip.open("b");
        assert_eq!(strip.items().copied().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(strip.focused(), Some(&"b"));
        assert_eq!(strip.columns()[1].width, Width::Half);
    }

    #[test]
    fn opening_right_of_a_column_keeps_focus_on_the_same_item() {
        for (index, items) in [
            (0, ["a", "new", "b", "c"]),
            (1, ["a", "b", "new", "c"]),
            (2, ["a", "b", "c", "new"]),
            (9, ["a", "b", "c", "new"]),
        ] {
            let mut strip = strip_of(&["a", "b", "c"]);
            strip.focus(1);
            strip.open_right_of(index, "new");
            assert_eq!(items_of(&strip), items);
            assert_eq!(strip.focused(), Some(&"b"), "right of {index}");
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
    fn a_column_goes_where_it_is_put_with_its_width_and_keeps_focus_on_the_same_item() {
        for (index, at, items) in [
            (0, 0, ["new", "a", "b"]),
            (1, 1, ["a", "new", "b"]),
            (2, 2, ["a", "b", "new"]),
            (9, 2, ["a", "b", "new"]),
        ] {
            let mut strip = strip_of(&["a", "b"]);
            let column = Column {
                item: "new",
                width: Width::Full,
            };
            assert_eq!(strip.insert(index, column), at);
            assert_eq!(items_of(&strip), items);
            assert_eq!(strip.columns()[at].width, Width::Full);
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
        strip.focus_left();
        assert_eq!(strip.focused(), Some(&"b"));
        strip.focus_left();
        strip.focus_left();
        assert_eq!(strip.focused(), Some(&"a"));
        strip.focus_right();
        assert_eq!(strip.focused(), Some(&"b"));
        strip.focus_right();
        strip.focus_right();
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
    fn opening_inserts_right_of_the_focused_column_not_at_the_end() {
        let mut strip = strip_of(&["a", "b"]);
        strip.focus_left();
        strip.open("c");
        assert_eq!(items_of(&strip), ["a", "c", "b"]);
        assert_eq!(strip.focused(), Some(&"c"));
    }

    #[test]
    fn closing_the_focused_column_focuses_its_right_neighbour_or_else_the_last() {
        let mut strip = strip_of(&["a", "b", "c"]);
        strip.focus_left();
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
        strip.focus_left();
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
        strip.move_left();
        assert_eq!(items_of(&strip), ["a", "c", "b"]);
        assert_eq!(strip.focused(), Some(&"c"));
        strip.move_left();
        strip.move_left();
        assert_eq!(items_of(&strip), ["c", "a", "b"]);
        assert_eq!(strip.focused(), Some(&"c"));
        strip.move_right();
        assert_eq!(items_of(&strip), ["a", "c", "b"]);
        strip.move_right();
        strip.move_right();
        assert_eq!(items_of(&strip), ["a", "b", "c"]);
        assert_eq!(strip.focused(), Some(&"c"));
    }

    #[test]
    fn cycling_steps_the_focused_column_through_the_width_presets() {
        let mut strip = strip_of(&["a", "b"]);
        let mut widths = Vec::new();
        for _ in 0..4 {
            strip.cycle_width();
            widths.push(strip.columns()[1].width);
        }
        assert_eq!(
            widths,
            [Width::TwoThirds, Width::Full, Width::OneThird, Width::Half]
        );
        assert_eq!(strip.columns()[0].width, Width::Half);
    }

    #[test]
    fn presets_leave_a_gap_between_columns_and_at_the_edges() {
        assert_eq!(Width::OneThird.points(1806.0), 594.0);
        assert_eq!(Width::Half.points(1806.0), 894.0);
        assert_eq!(Width::TwoThirds.points(1806.0), 1194.0);
        assert_eq!(Width::Full.points(1806.0), 1794.0);
    }

    #[test]
    fn a_narrow_viewport_does_not_shrink_columns_below_the_minimum() {
        assert_eq!(Width::OneThird.points(900.0), MIN_WIDTH);
        assert_eq!(Width::Half.points(900.0), MIN_WIDTH);
        assert_eq!(Width::TwoThirds.points(900.0), 590.0);
    }

    #[test]
    fn columns_are_laid_out_left_to_right_with_a_gap_around_each() {
        let mut strip = strip_of(&["a", "b"]);
        assert_eq!(strip.layout(1806.0).content_width, 1806.0);
        strip.open("c");
        assert_eq!(
            strip.layout(1806.0),
            Layout {
                columns: vec![
                    Placement {
                        x: 6.0,
                        width: 894.0
                    },
                    Placement {
                        x: 906.0,
                        width: 894.0
                    },
                    Placement {
                        x: 1806.0,
                        width: 894.0
                    },
                ],
                content_width: 2706.0,
            }
        );
    }

    #[test]
    fn content_that_fits_the_viewport_is_not_scrolled() {
        let strip = strip_of(&["a", "b"]);
        assert_eq!(strip.view_offset(100.0, 1806.0), 0.0);
    }

    #[test]
    fn a_hidden_focused_column_is_scrolled_to_the_nearer_edge_of_the_viewport() {
        let mut strip = strip_of(&["a", "b", "c"]);
        assert_eq!(strip.view_offset(0.0, 1806.0), 900.0);
        strip.focus_left();
        strip.focus_left();
        assert_eq!(strip.view_offset(900.0, 1806.0), 0.0);
    }

    #[test]
    fn a_focused_column_already_in_view_keeps_the_offset() {
        let mut strip = strip_of(&["a", "b", "c", "d"]);
        strip.focus_left();
        strip.focus_left();
        assert_eq!(strip.view_offset(600.0, 1806.0), 600.0);
    }

    #[test]
    fn a_focused_column_wider_than_the_viewport_shows_its_left_edge() {
        let strip = strip_of(&["a", "b"]);
        assert_eq!(strip.view_offset(518.0, 400.0), 456.0);
    }

    #[test]
    fn a_stale_offset_never_scrolls_past_the_content() {
        let mut strip = strip_of(&["a", "b", "c"]);
        assert_eq!(strip.view_offset(5000.0, 1806.0), 900.0);
        assert_eq!(strip.view_offset(1000.0, 1806.0), 900.0);
        strip.focus_left();
        strip.focus_left();
        assert_eq!(strip.view_offset(-100.0, 1806.0), 0.0);
    }
}
