//! What the pointer does on a terminal.

use super::{Reading, TerminalControl};
use crate::domain::wheel::Turn;
use crate::port::terminals::{PagerKey, Terminal};

/// The wheel turned over a terminal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheel {
    /// How far it turned.
    pub turn: Turn,
    /// How many lines a notch scrolls.
    pub lines_per_notch: f64,
    /// Whether Shift is held.
    pub shift: bool,
    /// How high a cell of the terminal is, in device pixels.
    pub cell_height: f64,
}

impl TerminalControl {
    /// Scrolls `terminal` through what it showed before, or copy mode while that is on, telling whether it did.
    ///
    /// A program on the alternate screen, which has nothing to scroll back to, gets a key that scrolls it for every notch, and for whole pages with Shift.
    /// Labels over the links go away, as they would no longer be where the links are.
    /// A terminal without its session stays where it is out of copy mode.
    pub fn wheel(&mut self, terminal: &mut impl Terminal, wheel: Wheel) -> bool {
        let by_keys = self.copy_mode().is_none() && terminal.modes().alternate_screen;
        let per_notch = if by_keys { 1.0 } else { wheel.lines_per_notch };
        let steps = self.wheel.steps(wheel.turn, per_notch, wheel.cell_height);
        if steps == 0 {
            return false;
        }
        let labelled = matches!(self.reading, Some(Reading::Links(_)));
        if labelled {
            self.leave();
        }
        match &mut self.reading {
            Some(Reading::CopyMode(copying)) => copying.mode_mut().scroll(steps),
            _ if self.lost.is_some() => return labelled,
            _ if by_keys => {
                terminal.press_pager_key(pager_key(steps > 0, wheel.shift), steps.unsigned_abs());
            }
            _ => terminal.scroll_lines(steps),
        }
        true
    }
}

/// The key that scrolls up or down by a line or by a page.
fn pager_key(up: bool, by_page: bool) -> PagerKey {
    match (up, by_page) {
        (true, false) => PagerKey::LineUp,
        (false, false) => PagerKey::LineDown,
        (true, true) => PagerKey::PageUp,
        (false, true) => PagerKey::PageDown,
    }
}
