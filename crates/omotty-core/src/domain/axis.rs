//! The line the strip runs along.

/// The line on which the columns of a strip follow one another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// To the right.
    Horizontal,
    /// Down.
    Vertical,
}

/// A side of a column, as it is seen in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    /// The step along a strip to the right that leads to the side.
    pub fn step(self) -> Step {
        match self {
            Self::Left => Step::Back,
            Self::Right => Step::Forward,
        }
    }
}

/// A step from one column to the next along the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Towards the start of the strip.
    Back,
    /// Towards the end of the strip.
    Forward,
}
