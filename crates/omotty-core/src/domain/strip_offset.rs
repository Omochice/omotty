//! How far the strip is scrolled.

use crate::domain::axis::Axis;
use crate::domain::strip::{Strip, Viewport};

/// How far a strip is scrolled along the axis it was last seen to run along.
#[derive(Debug, Clone, Copy)]
pub struct StripOffset {
    axis: Axis,
    /// In logical points.
    points: f32,
}

impl Default for StripOffset {
    /// The start of a strip.
    fn default() -> Self {
        Self {
            axis: Axis::Horizontal,
            points: 0.0,
        }
    }
}

impl StripOffset {
    /// Brings the focused column of `strip` into view, which runs along `axis` by now.
    ///
    /// Nothing moves while a button is `held`, unless the strip turned.
    // The press may have focused a column partly out of view, and scrolling to it at once would move it from under the pointer in the middle of a click.
    // A strip that turned has every column somewhere else in any case, and what it was scrolled by leads nowhere on the other axis.
    pub fn follow<T>(&mut self, strip: &Strip<T>, axis: Axis, viewport: Viewport, held: bool) {
        let turned = axis != self.axis;
        if held && !turned {
            return;
        }
        let previous = if turned { 0.0 } else { self.points };
        *self = Self {
            axis,
            points: strip.view_offset(previous, axis, viewport),
        };
    }

    /// How far to the right of and below the viewport's top-left corner the strip begins, in logical points.
    ///
    /// Negative along the axis once the start of the strip is out of view.
    pub fn beginning(&self) -> (f32, f32) {
        match self.axis {
            Axis::Horizontal => (-self.points, 0.0),
            Axis::Vertical => (0.0, -self.points),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: Viewport = Viewport {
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

    #[test]
    fn the_strip_is_moved_along_its_axis_until_the_focused_column_is_in_view() {
        for (axis, at) in [
            (Axis::Horizontal, (-900.0, 0.0)),
            (Axis::Vertical, (0.0, -900.0)),
        ] {
            let mut offset = StripOffset::default();
            offset.follow(&strip(), axis, SQUARE, false);
            assert_eq!(offset.beginning(), at, "{axis:?}");
        }
    }

    #[test]
    fn a_strip_stays_where_it_is_while_a_button_is_held() {
        let mut offset = StripOffset::default();
        offset.follow(&strip(), Axis::Horizontal, SQUARE, true);
        assert_eq!(offset.beginning(), (0.0, 0.0));
    }

    #[test]
    fn a_strip_that_turned_is_scrolled_from_its_start_whether_a_button_is_held_or_not() {
        for held in [false, true] {
            let mut strip = strip();
            let mut offset = StripOffset::default();
            offset.follow(&strip, Axis::Horizontal, SQUARE, false);
            // In view from the start as well as from where the strip is scrolled to, which would be kept.
            strip.focus(1);
            offset.follow(&strip, Axis::Vertical, SQUARE, held);
            assert_eq!(offset.beginning(), (0.0, 0.0), "{held}");
        }
    }

    #[test]
    fn a_strip_that_turned_shows_the_focused_column_though_a_button_is_held() {
        let mut offset = StripOffset::default();
        offset.follow(&strip(), Axis::Vertical, SQUARE, true);
        assert_eq!(offset.beginning(), (0.0, -900.0));
    }
}
