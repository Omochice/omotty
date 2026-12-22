//! What the pointer does on a terminal.

use super::{Reading, TerminalControl};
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
    /// Scrolls `terminal` through what it showed before, or copy mode while that is on, telling whether it did.
    ///
    /// Labels over the links go away, as they would no longer be where the links are.
    /// A terminal without its session stays where it is out of copy mode.
    pub fn wheel(&mut self, terminal: &mut impl Terminal, wheel: Wheel) -> bool {
        let lines = self
            .wheel
            .steps(wheel.turn, wheel.lines_per_notch, wheel.cell_height);
        if lines == 0 {
            return false;
        }
        let labelled = matches!(self.reading, Some(Reading::Links(_)));
        if labelled {
            self.leave();
        }
        match &mut self.reading {
            Some(Reading::CopyMode(copying)) => copying.mode_mut().scroll(lines),
            _ if self.lost.is_some() => return labelled,
            _ => terminal.scroll_lines(lines),
        }
        true
    }
}
