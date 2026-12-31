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

/// Where a [`Scroll`] leads in a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distance {
    /// This many rows up, or down when negative.
    Rows(i32),
    /// To the oldest row.
    ToTop,
    /// To the newest row.
    ToBottom,
}

impl Scroll {
    /// Where this leads in a terminal that is `height` rows high.
    pub fn distance(self, height: u16) -> Distance {
        let half = i32::from(height / 2).max(1);
        match self {
            Self::StepUp => Distance::Rows(1),
            Self::StepDown => Distance::Rows(-1),
            Self::HalfPageUp => Distance::Rows(half),
            Self::HalfPageDown => Distance::Rows(-half),
            Self::Top => Distance::ToTop,
            Self::Bottom => Distance::ToBottom,
        }
    }
}

/// A prompt of the shell in a terminal, told from the top of what the terminal shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptJump {
    /// The nearest one above.
    Previous,
    /// The nearest one below.
    Next,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_page_is_half_the_rows_but_never_none() {
        for (height, half) in [(24, 12), (25, 12), (1, 1)] {
            assert_eq!(Scroll::HalfPageUp.distance(height), Distance::Rows(half));
            assert_eq!(Scroll::HalfPageDown.distance(height), Distance::Rows(-half));
        }
    }
}
