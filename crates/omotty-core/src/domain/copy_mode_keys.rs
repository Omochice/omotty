//! The keys that start copy mode on a terminal and run it, bound as Vim binds its own.

use crate::domain::copy_mode::{Motion, SelectionKind};
use crate::domain::key_input::{Key, KeyInput};
use crate::domain::strip_keys::{ALT, Chord};

/// The chord that starts copy mode.
// Far from Ctrl+C on purpose: a chord a slip away from it would interrupt the program whose output was about to be copied.
pub const ENTER: Chord<'static> = Chord {
    modifiers: ALT,
    key: "q",
};

/// What a key asks of copy mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyCommand {
    /// Moves the cursor.
    Go(Motion),
    /// Starts, stops or changes the selection.
    Select(SelectionKind),
    /// Copies the selection and leaves.
    Copy,
    /// Leaves without copying.
    Leave,
}

/// The command `input` stands for in copy mode, or `None` for a key bound to nothing.
///
/// Shift is let through, as it is what types `$` and `V`.
pub fn copy_command(input: &KeyInput) -> Option<CopyCommand> {
    let modifiers = input.modifiers;
    let text = match &input.key {
        Key::Escape => return Some(CopyCommand::Leave),
        Key::Character(text) if !(modifiers.alt || modifiers.platform) => text.as_str(),
        _ => return None,
    };
    let command = match (text, modifiers.control) {
        // Vim takes these two with Control, and a page takes them bare, so both are read.
        ("d", _) => CopyCommand::Go(Motion::HalfScreenDown),
        ("u", _) => CopyCommand::Go(Motion::HalfScreenUp),
        ("h", false) => CopyCommand::Go(Motion::Left),
        ("j", false) => CopyCommand::Go(Motion::Down),
        ("k", false) => CopyCommand::Go(Motion::Up),
        ("l", false) => CopyCommand::Go(Motion::Right),
        ("0", false) => CopyCommand::Go(Motion::RowStart),
        ("$", false) => CopyCommand::Go(Motion::RowEnd),
        ("w", false) => CopyCommand::Go(Motion::NextWord),
        ("b", false) => CopyCommand::Go(Motion::PreviousWord),
        ("e", false) => CopyCommand::Go(Motion::WordEnd),
        ("v", false) => CopyCommand::Select(SelectionKind::Characters),
        ("V", false) => CopyCommand::Select(SelectionKind::Rows),
        ("y", false) => CopyCommand::Copy,
        ("q", false) => CopyCommand::Leave,
        _ => return None,
    };
    Some(command)
}
