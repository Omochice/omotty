//! What a program that asked for the mouse is told of it.

use crate::domain::geometry::Point;
use crate::domain::screen_text::Position;
use crate::domain::strip_keys::Modifiers;

/// What the mouse did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseAction {
    /// The wheel turned up by a notch.
    WheelUp,
    /// The wheel turned down by a notch.
    WheelDown,
}

/// Something the mouse did over the screen of a program.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouseReport {
    /// What it did.
    pub action: MouseAction,
    /// The modifiers held meanwhile.
    pub modifiers: Modifiers,
    /// The cell it did so on, counted from 0.
    pub cell: Position,
    /// Where it did so, in device pixels from the top-left corner of the first cell.
    pub pixel: Point,
}
