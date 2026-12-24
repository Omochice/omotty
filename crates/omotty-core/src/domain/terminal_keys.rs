//! The chords omotty answers to on a terminal, ahead of the program in it.

use crate::domain::action_name::name_actions;
use crate::domain::bindings::Bindings;
use crate::domain::scroll::{PromptJump, Scroll};
use crate::domain::strip_keys::{ALT, CMD, Chord, SHIFT};

/// What a chord asks of the focused terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalAction {
    /// Starts copy mode.
    CopyMode,
    /// Copies the text selected in copy mode.
    Copy,
    /// Pastes the text on the clipboard.
    Paste,
    /// Scrolls through what the terminal showed before.
    Scroll(Scroll),
    /// Shows another prompt of the shell, with what the command after it wrote.
    JumpToPrompt(PromptJump),
    /// Asks for text to look for in what the terminal showed.
    Search,
    /// Labels the links on screen, for one to be opened by typing its label.
    Links,
}

name_actions!(TerminalAction {
    CopyMode => "copy-mode",
    Copy => "copy",
    Paste => "paste",
    Scroll(Scroll::StepDown) => "scroll-down",
    Scroll(Scroll::StepUp) => "scroll-up",
    Scroll(Scroll::HalfPageDown) => "half-page-down",
    Scroll(Scroll::HalfPageUp) => "half-page-up",
    Scroll(Scroll::Top) => "top",
    Scroll(Scroll::Bottom) => "bottom",
    JumpToPrompt(PromptJump::Previous) => "previous-prompt",
    JumpToPrompt(PromptJump::Next) => "next-prompt",
    Search => "search",
    Links => "links",
});

/// The chords bound to terminal actions unless the user says otherwise.
pub fn terminal_bindings() -> Bindings<TerminalAction> {
    let bound = |modifiers, key, action| (Chord { modifiers, key }, action);
    Bindings::new(&[
        // Far from Ctrl+C on purpose: a chord a slip away from it would interrupt the program whose output was about to be copied.
        bound(ALT, "q", TerminalAction::CopyMode),
        bound(CMD, "c", TerminalAction::Copy),
        bound(CMD, "v", TerminalAction::Paste),
        bound(CMD, "f", TerminalAction::Search),
        bound(ALT, "o", TerminalAction::Links),
        bound(ALT, "y", TerminalAction::Scroll(Scroll::StepUp)),
        bound(ALT, "e", TerminalAction::Scroll(Scroll::StepDown)),
        bound(ALT, "u", TerminalAction::Scroll(Scroll::HalfPageUp)),
        bound(ALT, "d", TerminalAction::Scroll(Scroll::HalfPageDown)),
        // Shifted, because the program in the terminal has the paging keys to itself.
        bound(SHIFT, "page_up", TerminalAction::Scroll(Scroll::HalfPageUp)),
        bound(
            SHIFT,
            "page_down",
            TerminalAction::Scroll(Scroll::HalfPageDown),
        ),
        bound(CMD, "home", TerminalAction::Scroll(Scroll::Top)),
        bound(CMD, "end", TerminalAction::Scroll(Scroll::Bottom)),
        bound(
            CMD,
            "up",
            TerminalAction::JumpToPrompt(PromptJump::Previous),
        ),
        bound(CMD, "down", TerminalAction::JumpToPrompt(PromptJump::Next)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::strip_keys::Modifiers;

    #[test]
    fn alt_q_starts_copy_mode_cmd_c_copies_cmd_v_pastes_and_alt_o_labels_links() {
        let asked = |modifiers, key| terminal_bindings().action(Chord { modifiers, key });
        assert_eq!(asked(ALT, "q"), Some(TerminalAction::CopyMode));
        assert_eq!(asked(CMD, "c"), Some(TerminalAction::Copy));
        assert_eq!(asked(CMD, "v"), Some(TerminalAction::Paste));
        assert_eq!(asked(ALT, "o"), Some(TerminalAction::Links));
    }

    #[test]
    fn ctrl_c_is_left_to_the_program() {
        let chord = Chord {
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
            key: "c",
        };
        assert_eq!(terminal_bindings().action(chord), None);
    }

    #[test]
    fn alt_with_the_letters_vim_scrolls_by_with_control_scrolls() {
        for (key, scroll) in [
            ("y", Scroll::StepUp),
            ("e", Scroll::StepDown),
            ("u", Scroll::HalfPageUp),
            ("d", Scroll::HalfPageDown),
        ] {
            let chord = Chord {
                modifiers: ALT,
                key,
            };
            assert_eq!(
                terminal_bindings().action(chord),
                Some(TerminalAction::Scroll(scroll))
            );
        }
    }

    #[test]
    fn cmd_with_the_vertical_arrows_jumps_between_prompts() {
        let asked = |key| {
            terminal_bindings().action(Chord {
                modifiers: CMD,
                key,
            })
        };
        assert_eq!(
            asked("up"),
            Some(TerminalAction::JumpToPrompt(PromptJump::Previous))
        );
        assert_eq!(
            asked("down"),
            Some(TerminalAction::JumpToPrompt(PromptJump::Next))
        );
    }

    #[test]
    fn the_paging_keys_alone_are_left_to_the_program() {
        let chord = Chord {
            modifiers: Modifiers::default(),
            key: "page_up",
        };
        assert_eq!(terminal_bindings().action(chord), None);
    }
}
