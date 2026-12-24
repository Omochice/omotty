//! The line the strip runs along.

/// The line on which the columns of a strip follow one another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// To the right.
    Horizontal,
    /// Down.
    Vertical,
}

/// A step from one column to the next along the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Towards the start of the strip.
    Back,
    /// Towards the end of the strip.
    Forward,
}
