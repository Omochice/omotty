//! How large the text of the terminals is.

/// The size felis falls back to, in logical pixels.
const DEFAULT: f32 = 13.0;

/// The size of the text in every terminal, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontSize {
    now: f32,
}

impl Default for FontSize {
    fn default() -> Self {
        Self::new(DEFAULT)
    }
}

impl FontSize {
    /// The size of `logical_px` logical pixels.
    pub fn new(logical_px: f32) -> Self {
        Self { now: logical_px }
    }

    /// The size, in logical pixels.
    pub fn logical_px(self) -> f32 {
        self.now
    }
}
