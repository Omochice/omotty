//! What the pointer does on a terminal.

use super::TerminalControl;
use crate::domain::wheel::Turn;
use crate::port::terminals::Terminal;

/// The wheel turned over a terminal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheel {
    /// How far it turned.
    pub turn: Turn,
    /// How many lines a notch scrolls.
    pub lines_per_notch: f64,
    /// How high a cell of the terminal is, in device pixels.
    pub cell_height: f64,
}

impl TerminalControl {
    /// Scrolls `terminal` through what it showed before, telling whether it did.
    ///
    /// A terminal without its session or held still for reading stays where it is.
    pub fn wheel(&mut self, terminal: &mut impl Terminal, wheel: Wheel) -> bool {
        if self.reading.is_some() || self.lost.is_some() {
            return false;
        }
        let lines = self
            .wheel
            .steps(wheel.turn, wheel.lines_per_notch, wheel.cell_height);
        if lines != 0 {
            terminal.scroll_lines(lines);
        }
        lines != 0
    }
}
