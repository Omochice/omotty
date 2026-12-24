//! What the pointer does on a terminal.

use super::{Reading, TerminalControl};
use crate::domain::cell_grid::CellGrid;
use crate::domain::geometry::Point;
use crate::domain::mouse_report::{MouseAction, MouseReport};
use crate::domain::screen_text::Position;
use crate::domain::strip_keys::Modifiers;
use crate::domain::wheel::Turn;
use crate::port::terminals::{Modes, PagerKey, Terminal};

/// The wheel turned over a terminal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheel {
    /// How far it turned.
    pub turn: Turn,
    /// How many lines a notch scrolls.
    pub lines_per_notch: f64,
    /// The modifiers held meanwhile.
    pub modifiers: Modifiers,
    /// Where the pointer is.
    pub spot: Spot,
}

/// A place on the screen of a terminal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    /// The place itself, in device pixels of the window.
    pub at: Point,
    /// Where the cells of the terminal are.
    pub grid: CellGrid,
}

impl Spot {
    /// The cell there, or the nearest one beside the cells.
    pub fn cell(self) -> Position {
        self.grid.nearest_cell(self.at)
    }

    /// Whether the pointer may have got here from `other` by the trembling of the hand alone.
    pub fn is_near(self, other: Self) -> bool {
        self.at.distance(other.at) < self.grid.tremble()
    }

    /// How many rows it lies above the cells, or below them when negative.
    pub fn rows_beyond(self) -> i32 {
        self.grid.rows_beyond(self.at)
    }

    /// What the program is told when the mouse did `action` here.
    fn report(self, action: MouseAction, modifiers: Modifiers) -> MouseReport {
        let Self { at, grid } = self;
        MouseReport {
            action,
            modifiers,
            cell: self.cell(),
            pixel: Point {
                x: at.x - grid.origin.x,
                y: at.y - grid.origin.y,
            },
        }
    }
}

/// Who a turn of the wheel is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WheelFor {
    /// The program, which asked for the mouse.
    Program,
    /// The program, which has to be scrolled by keys.
    PagerKeys,
    /// What the user reads: copy mode or what the terminal showed before.
    Reader,
}

impl WheelFor {
    fn of(modes: Modes, shift: bool) -> Self {
        // With Shift the user means the history, which is out of reach only where there is none.
        if modes.mouse && (!shift || modes.alternate_screen) {
            Self::Program
        } else if modes.alternate_screen {
            Self::PagerKeys
        } else {
            Self::Reader
        }
    }
}

impl TerminalControl {
    /// Whether the presses and moves of the pointer over `terminal` are for its program, which has to have asked for them.
    ///
    /// Holding Shift keeps the pointer with omotty, and so does reading the terminal or having scrolled it back, as the rows shown are then not those the program would take the cells for.
    pub fn program_has_pointer(&self, terminal: &impl Terminal, modifiers: Modifiers) -> bool {
        !modifiers.shift
            && self.reading.is_none()
            && self.lost.is_none()
            && !terminal.scrolled_back()
            && terminal.modes().mouse
    }

    /// Tells the program in `terminal` that the mouse did `action` at `spot`, as long as there is one.
    pub fn report_mouse(
        &self,
        terminal: &impl Terminal,
        action: MouseAction,
        modifiers: Modifiers,
        spot: Spot,
    ) {
        if self.lost.is_none() {
            terminal.report_mouse(spot.report(action, modifiers));
        }
    }

    /// Scrolls `terminal` through what it showed before, or copy mode while that is on, telling whether it did.
    ///
    /// A terminal that is scrolled back goes on scrolling until its bottom is on screen again.
    /// At the bottom, a program that asked for the mouse is told of every notch instead, unless Shift asks for the history.
    /// Any other program on the alternate screen, which has nothing to scroll back to, gets a key that scrolls it for every notch, and for whole pages with Shift.
    /// Labels over the links go away, as they would no longer be where the links are.
    /// A terminal without its session stays where it is out of copy mode.
    pub fn wheel(&mut self, terminal: &mut impl Terminal, wheel: Wheel) -> bool {
        let Wheel {
            modifiers, spot, ..
        } = wheel;
        let wheel_for = if self.copy_mode().is_some() || terminal.scrolled_back() {
            WheelFor::Reader
        } else {
            WheelFor::of(terminal.modes(), modifiers.shift)
        };
        let per_notch = match wheel_for {
            WheelFor::Reader => wheel.lines_per_notch,
            WheelFor::Program | WheelFor::PagerKeys => 1.0,
        };
        let steps = self
            .wheel
            .steps(wheel.turn, per_notch, spot.grid.cell_height);
        if steps == 0 {
            return false;
        }
        let labelled = matches!(self.reading, Some(Reading::Links(_)));
        if labelled {
            self.leave();
        }
        if let Some(Reading::CopyMode(copying)) = &mut self.reading {
            copying.mode_mut().scroll(steps);
            return true;
        }
        if self.lost.is_some() {
            return labelled;
        }
        let (up, times) = (steps > 0, steps.unsigned_abs());
        match wheel_for {
            WheelFor::Reader => terminal.scroll_lines(steps),
            WheelFor::PagerKeys => terminal.press_pager_key(pager_key(up, modifiers.shift), times),
            WheelFor::Program => {
                let action = if up {
                    MouseAction::WheelUp
                } else {
                    MouseAction::WheelDown
                };
                for _ in 0..times {
                    terminal.report_mouse(spot.report(action, modifiers));
                }
            }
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
