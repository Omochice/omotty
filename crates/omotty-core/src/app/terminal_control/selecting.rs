//! Selecting the text of a terminal with the pointer, which copy mode holds.

use super::{Reading, Spot, TerminalControl};
use crate::domain::copy_mode::CopyMode;
use crate::port::terminals::Terminal;

/// One step of the left button towards a selection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SelectStep {
    /// The button was pressed.
    Press {
        /// Where the pointer was.
        spot: Spot,
        /// How many times in a row it was by now, 2 for a double click.
        clicks: u32,
    },
    /// The pointer is here with the button held.
    Drag(Spot),
    /// The button is held on with the pointer here, beyond the top or the bottom, which scrolls by as many rows as it is away from them.
    Scroll(Spot),
    /// The button was let go.
    Release,
}

/// What the pointer has to do with the copy mode of a terminal.
#[derive(Debug, Default)]
pub(super) struct Selecting {
    /// Whether the pointer started the copy mode that is on.
    started_copy_mode: bool,
    drag: Option<Drag>,
}

/// How far a press that may become a selection has come.
#[derive(Debug, Clone, Copy)]
enum Drag {
    /// Nothing is selected, as the pointer has not left the cell pressed on or is still near where it went down.
    Pressed(Spot),
    /// The selection follows the pointer.
    Following,
}

impl TerminalControl {
    /// Takes one step towards a selection on `terminal`, telling whether that changed anything.
    ///
    /// Dragging selects characters in copy mode, which it starts unless it is on, and which stays on with the selection once the button is let go.
    /// A double click selects the word it is on and a triple click the row, and the fourth click starts over.
    /// A single click without a drag leaves copy mode when the pointer had started it.
    pub fn select(&mut self, terminal: &mut impl Terminal, step: SelectStep) -> bool {
        match (step, self.selecting.drag) {
            // The edge of a cell may be right beside the pointer, and copy mode started by a mere click would take the keys typed next.
            (SelectStep::Drag(spot) | SelectStep::Scroll(spot), Some(Drag::Pressed(from)))
                if spot.is_near(from) =>
            {
                false
            }
            (SelectStep::Press { spot, clicks }, _) => {
                let cell = spot.cell();
                match clicks % 3 {
                    2 => self.copy_mode_for_pointer(terminal).select_word_at(cell),
                    0 => self.copy_mode_for_pointer(terminal).select_row_at(cell),
                    _ => {
                        self.selecting.drag = Some(Drag::Pressed(spot));
                        return false;
                    }
                }
                self.selecting.drag = None;
                true
            }
            (SelectStep::Drag(spot), Some(Drag::Pressed(from))) if spot.cell() != from.cell() => {
                self.selecting.drag = Some(Drag::Following);
                self.copy_mode_for_pointer(terminal)
                    .select(from.cell(), spot.cell());
                true
            }
            (SelectStep::Drag(spot), Some(Drag::Following)) => match &mut self.reading {
                Some(Reading::CopyMode(copying)) => copying.mode_mut().select_to(spot.cell()),
                _ => false,
            },
            // Pulled straight over the edge from the outermost row, which never brings the pointer nearer to another cell.
            // A press already beyond the edge has not been pulled anywhere, and may be a mere click.
            (SelectStep::Scroll(spot), Some(Drag::Pressed(from))) if from.rows_beyond() == 0 => {
                self.selecting.drag = Some(Drag::Following);
                let copy_mode = self.copy_mode_for_pointer(terminal);
                copy_mode.select(from.cell(), spot.cell());
                copy_mode.scroll(spot.rows_beyond());
                copy_mode.select_to(spot.cell());
                true
            }
            (SelectStep::Scroll(spot), Some(Drag::Following)) => match &mut self.reading {
                Some(Reading::CopyMode(copying)) => {
                    let copy_mode = copying.mode_mut();
                    let top = copy_mode.top();
                    copy_mode.scroll(spot.rows_beyond());
                    copy_mode.select_to(spot.cell());
                    copy_mode.top() != top
                }
                _ => false,
            },
            (SelectStep::Drag(_) | SelectStep::Scroll(_), _) => false,
            (SelectStep::Release, drag) => {
                self.selecting.drag = None;
                let leaves =
                    matches!(drag, Some(Drag::Pressed(_))) && self.selecting.started_copy_mode;
                if leaves {
                    self.leave();
                }
                leaves
            }
        }
    }

    /// The copy mode that is on, or else one started on what `terminal` shows.
    fn copy_mode_for_pointer(&mut self, terminal: &mut impl Terminal) -> &mut CopyMode {
        if self.copy_mode().is_none() {
            self.start_copy_mode(terminal);
            self.selecting.started_copy_mode = true;
        }
        match &mut self.reading {
            Some(Reading::CopyMode(copying)) => copying.mode_mut(),
            _ => unreachable!("copy mode was started where it was not on"),
        }
    }
}
