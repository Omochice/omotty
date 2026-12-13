//! A key going down or up, with the physical key it happened on.
//!
//! Kept apart from [`crate::domain::pty_keys`], which only knows presses and the bytes they write, because a release and a physical key matter to nothing a PTY receives.

// Re-exported as `Url` is from the pages port, so that the binary and the adapters name a key's position through the core rather than each depending on the crate.
pub use keyboard_types::Code;

use crate::domain::pty_keys::KeyInput;

/// Names a physical key for as long as the app runs, whatever the layout makes it type.
///
/// The value is the platform's scancode where there is one, so it tells a press and its release apart from other keys even when the modifiers changed in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCode(pub u32);

/// One key going down or up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyStroke {
    /// The key as the layout and the modifiers produced it, with the text it types.
    pub input: KeyInput,
    /// The physical key, for matching a release to its press.
    pub code: KeyCode,
    /// The key's position as the W3C UI Events `code` names it, whatever the layout makes it type.
    pub position: Code,
    /// Whether the key went down rather than up.
    pub pressed: bool,
    /// Whether the press is the key repeating while held.
    pub repeat: bool,
}
