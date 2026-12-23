//! Selecting the text of a terminal with the pointer, which copy mode holds.

use super::{Reading, TerminalControl};
use crate::domain::copy_mode::CopyMode;
use crate::domain::screen_text::Position;
use crate::port::terminals::Terminal;

/// One step of the left button towards a selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectStep {
    /// The button was pressed on a cell.
    Press {
        /// The cell.
        cell: Position,
        /// How many times in a row it was by now, 2 for a double click.
        clicks: u32,
        /// Whether the pointer was level with the cells rather than above or below them.
        level: bool,
    },
    /// The pointer is on this cell with the button held.
    Drag(Position),
    /// The button is held on with the pointer beyond the top or the bottom.
    Scroll {
        /// How many rows further up to show, or further down when negative.
        rows: i32,
        /// The cell nearest to the pointer.
        cell: Position,
    },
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
    /// Nothing is selected, as the pointer has not left the cell pressed on.
    Pressed { cell: Position, level: bool },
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
            (
                SelectStep::Press {
                    cell,
                    clicks,
                    level,
                },
                _,
            ) => {
                match clicks % 3 {
                    2 => self.copy_mode_for_pointer(terminal).select_word_at(cell),
                    0 => self.copy_mode_for_pointer(terminal).select_row_at(cell),
                    _ => {
                        self.selecting.drag = Some(Drag::Pressed { cell, level });
                        return false;
                    }
                }
                self.selecting.drag = None;
                true
            }
            (SelectStep::Drag(cell), Some(Drag::Pressed { cell: from, .. })) if cell != from => {
                self.selecting.drag = Some(Drag::Following);
                self.copy_mode_for_pointer(terminal).select(from, cell);
                true
            }
            (SelectStep::Drag(cell), Some(Drag::Following)) => match &mut self.reading {
                Some(Reading::CopyMode(copying)) => copying.mode_mut().select_to(cell),
                _ => false,
            },
            // Pulled straight over the edge from the outermost row, which never brings the pointer nearer to another cell.
            // A press already beyond the edge has not been pulled anywhere, and may be a mere click.
            (
                SelectStep::Scroll { rows, cell },
                Some(Drag::Pressed {
                    cell: from,
                    level: true,
                }),
            ) => {
                self.selecting.drag = Some(Drag::Following);
                let copy_mode = self.copy_mode_for_pointer(terminal);
                copy_mode.select(from, cell);
                copy_mode.scroll(rows);
                copy_mode.select_to(cell);
                true
            }
            (SelectStep::Scroll { rows, cell }, Some(Drag::Following)) => match &mut self.reading {
                Some(Reading::CopyMode(copying)) => {
                    let copy_mode = copying.mode_mut();
                    let top = copy_mode.top();
                    copy_mode.scroll(rows);
                    copy_mode.select_to(cell);
                    copy_mode.top() != top
                }
                _ => false,
            },
            (SelectStep::Drag(_) | SelectStep::Scroll { .. }, _) => false,
            (SelectStep::Release, drag) => {
                self.selecting.drag = None;
                let leaves =
                    matches!(drag, Some(Drag::Pressed { .. })) && self.selecting.started_copy_mode;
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
