//! How far the strip is scrolled.

use crate::domain::axis::Axis;
use crate::domain::strip::{Placement, Strip, Viewport};

/// How far a strip is scrolled to the right.
#[derive(Debug, Clone, Copy, Default)]
pub struct StripOffset {
    /// In logical points.
    points: f32,
}

impl StripOffset {
    /// Brings the focused column of `strip` into view.
    ///
    /// Nothing moves while a button is `held`.
    // The press may have focused a column partly out of view, and scrolling to it at once would move it from under the pointer in the middle of a click.
    pub fn follow<T>(&mut self, strip: &Strip<T>, viewport: Viewport, held: bool) {
        if !held {
            self.points = strip.view_offset(self.points, Axis::Horizontal, viewport);
        }
    }

    /// Where in the viewport the column placed at `placement` in the strip is shown.
    pub fn shown(&self, placement: Placement) -> Placement {
        Placement {
            left: placement.left - self.points,
            ..placement
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWPORT: Viewport = Viewport {
        width: 1806.0,
        height: 1806.0,
    };

    /// Three columns of half the viewport, the last one focused.
    fn strip() -> Strip<char> {
        let mut strip = Strip::new('a');
        strip.open('b');
        strip.open('c');
        strip
    }

    /// Where the first column of `strip()` is shown.
    fn first(offset: &StripOffset) -> (f32, f32) {
        let layout = strip().layout(Axis::Horizontal, VIEWPORT);
        let shown = offset.shown(layout[0]);
        (shown.left, shown.top)
    }

    #[test]
    fn the_columns_are_moved_until_the_focused_one_is_in_view() {
        let mut offset = StripOffset::default();
        offset.follow(&strip(), VIEWPORT, false);
        assert_eq!(first(&offset), (-894.0, 6.0));
    }

    #[test]
    fn nothing_moves_from_under_a_held_button() {
        let mut offset = StripOffset::default();
        offset.follow(&strip(), VIEWPORT, true);
        assert_eq!(first(&offset), (6.0, 6.0));
    }
}
