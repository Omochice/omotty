//! The line the strip runs along.

/// How many times as tall as wide a window is before a strip that runs to the right turns down.
// Between half of a 16:9 screen, which is about 1.1 times as tall, and half of a 16:10 one, which is 1.2 times or more and seldom has room for two columns side by side.
const TURNS_DOWN_ABOVE: f64 = 1.18;

/// How many times as tall as wide a window is at least for a strip that runs down to go on doing so.
// Less than the other one, so that a window dragged along the edge does not turn the strip to and fro.
const TURNS_BACK_BELOW: f64 = 1.13;

/// The line on which the columns of a strip follow one another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// To the right.
    Horizontal,
    /// Down.
    Vertical,
}

impl Axis {
    /// The axis of the strip in a window of this size in pixels, when it ran along `self` so far.
    ///
    /// A window without area, as a minimised one may be, says nothing of its shape and turns no strip.
    pub fn in_window(self, width: u32, height: u32) -> Self {
        if width == 0 || height == 0 {
            return self;
        }
        let tallness = f64::from(height) / f64::from(width);
        if tallness > TURNS_DOWN_ABOVE {
            Self::Vertical
        } else if tallness < TURNS_BACK_BELOW {
            Self::Horizontal
        } else {
            self
        }
    }

    /// The step along the strip that leads to `side`, or `None` when that side lies across it.
    pub fn step(self, side: Side) -> Option<Step> {
        match (self, side) {
            (Self::Horizontal, Side::Left) | (Self::Vertical, Side::Up) => Some(Step::Back),
            (Self::Horizontal, Side::Right) | (Self::Vertical, Side::Down) => Some(Step::Forward),
            (Self::Horizontal, Side::Up | Side::Down)
            | (Self::Vertical, Side::Left | Side::Right) => None,
        }
    }
}

/// A side of a column, as it is seen in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

/// A step from one column to the next along the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Towards the start of the strip.
    Back,
    /// Towards the end of the strip.
    Forward,
}

#[cfg(test)]
mod tests {
    use super::Axis::{Horizontal, Vertical};
    use super::*;

    #[test]
    fn a_strip_turns_down_in_a_window_tall_enough_and_back_only_in_a_clearly_less_tall_one() {
        for (height, from_horizontal, from_vertical) in [
            (600, Horizontal, Horizontal),
            (1000, Horizontal, Horizontal),
            (1129, Horizontal, Horizontal),
            (1130, Horizontal, Vertical),
            (1150, Horizontal, Vertical),
            (1180, Horizontal, Vertical),
            (1181, Vertical, Vertical),
            (3000, Vertical, Vertical),
        ] {
            assert_eq!(
                Horizontal.in_window(1000, height),
                from_horizontal,
                "{height}"
            );
            assert_eq!(Vertical.in_window(1000, height), from_vertical, "{height}");
        }
    }

    #[test]
    fn a_window_without_area_turns_no_strip() {
        for axis in [Horizontal, Vertical] {
            for (width, height) in [(0, 0), (0, 900), (900, 0)] {
                assert_eq!(axis.in_window(width, height), axis, "{width} x {height}");
            }
        }
    }

    #[test]
    fn a_side_is_a_step_along_the_strip_or_lies_across_it() {
        for (side, along_horizontal, along_vertical) in [
            (Side::Left, Some(Step::Back), None),
            (Side::Right, Some(Step::Forward), None),
            (Side::Up, None, Some(Step::Back)),
            (Side::Down, None, Some(Step::Forward)),
        ] {
            assert_eq!(Horizontal.step(side), along_horizontal, "{side:?}");
            assert_eq!(Vertical.step(side), along_vertical, "{side:?}");
        }
    }
}
