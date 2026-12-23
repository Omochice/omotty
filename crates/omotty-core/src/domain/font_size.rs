//! How large the text of the terminals is.

/// The size felis falls back to, in logical pixels.
const DEFAULT: f32 = 13.0;

/// How far one step goes, in logical pixels.
const STEP: f32 = 1.0;

/// The smallest and the largest size felis draws text in, in logical pixels.
const SMALLEST: f32 = 4.0;
const LARGEST: f32 = 72.0;

/// The size of the text in every terminal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontSize {
    start: f32,
    now: f32,
}

/// A change to the size of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontSizeChange {
    /// One step larger.
    Larger,
    /// One step smaller.
    Smaller,
    /// Back to the size at the start.
    Reset,
}

impl Default for FontSize {
    fn default() -> Self {
        Self::new(DEFAULT)
    }
}

impl FontSize {
    /// The size of `logical_px` logical pixels.
    pub fn new(logical_px: f32) -> Self {
        Self {
            start: logical_px,
            now: logical_px,
        }
    }

    /// The size after `change`, which is the same when it cannot get any larger or smaller.
    pub fn changed(self, change: FontSizeChange) -> Self {
        let now = match change {
            FontSizeChange::Larger => (self.now + STEP).min(LARGEST),
            FontSizeChange::Smaller => (self.now - STEP).max(SMALLEST),
            FontSizeChange::Reset => self.start,
        };
        Self { now, ..self }
    }

    /// The size, in logical pixels.
    pub fn logical_px(self) -> f32 {
        self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(start: f32, changes: &[FontSizeChange]) -> f32 {
        let size = changes
            .iter()
            .fold(FontSize::new(start), |size, &change| size.changed(change));
        size.logical_px()
    }

    #[test]
    fn a_step_makes_the_text_larger_or_smaller_and_a_reset_undoes_every_step() {
        use FontSizeChange::{Larger, Reset, Smaller};
        assert_eq!(after(14.5, &[Larger, Larger]), 16.5);
        assert_eq!(after(14.5, &[Smaller]), 13.5);
        assert_eq!(after(14.5, &[Larger, Larger, Reset]), 14.5);
    }

    #[test]
    fn steps_past_the_ends_are_not_kept() {
        use FontSizeChange::{Larger, Smaller};
        assert_eq!(after(71.5, &[Larger, Larger, Larger]), 72.0);
        assert_eq!(after(71.5, &[Larger, Larger, Larger, Smaller]), 71.0);
        assert_eq!(after(4.5, &[Smaller, Smaller, Smaller]), 4.0);
    }
}
