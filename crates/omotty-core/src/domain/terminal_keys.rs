//! The chords omotty answers to on a terminal, ahead of the program in it.

use crate::domain::bindings::Bindings;
use crate::domain::strip_keys::{ALT, CMD, Chord};

/// What a chord asks of the focused terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalAction {
    /// Starts copy mode.
    CopyMode,
    /// Pastes the text on the clipboard.
    Paste,
}

/// The chords bound to terminal actions unless the user says otherwise.
pub fn terminal_bindings() -> Bindings<TerminalAction> {
    let bound = |modifiers, key, action| (Chord { modifiers, key }, action);
    Bindings::new(&[
        // Far from Ctrl+C on purpose: a chord a slip away from it would interrupt the program whose output was about to be copied.
        bound(ALT, "q", TerminalAction::CopyMode),
        bound(CMD, "v", TerminalAction::Paste),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_q_starts_copy_mode_and_cmd_v_pastes() {
        let asked = |modifiers, key| terminal_bindings().action(Chord { modifiers, key });
        assert_eq!(asked(ALT, "q"), Some(TerminalAction::CopyMode));
        assert_eq!(asked(CMD, "v"), Some(TerminalAction::Paste));
    }
}
