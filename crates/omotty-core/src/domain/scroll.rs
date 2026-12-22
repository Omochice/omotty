//! How far the content of a column is asked to scroll, and which prompt of a shell a terminal is asked to show.

/// A way to scroll a page or a terminal, in steps it sizes itself, because only it knows its height and the size of what it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    /// Down by one step.
    StepDown,
    /// Up by one step.
    StepUp,
    /// Down by half its height.
    HalfPageDown,
    /// Up by half its height.
    HalfPageUp,
    /// To the top.
    Top,
    /// To the bottom.
    Bottom,
}

/// A prompt of the shell in a terminal, told from the top of what the terminal shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptJump {
    /// The nearest one above.
    Previous,
    /// The nearest one below.
    Next,
}
