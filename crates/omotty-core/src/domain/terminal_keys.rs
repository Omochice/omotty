//! The chords omotty answers to on a terminal, ahead of the program in it.

use crate::domain::action_name::NamedAction;
use crate::domain::bindings::Bindings;
use crate::domain::scroll::{PromptJump, Scroll};
use crate::domain::strip_keys::{ALT, CMD, Chord, SHIFT};

/// What a chord asks of the focused terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalAction {
    /// Starts copy mode.
    CopyMode,
    /// Pastes the text on the clipboard.
    Paste,
    /// Scrolls through what the terminal showed before.
    Scroll(Scroll),
    /// Shows another prompt of the shell, with what the command after it wrote.
    JumpToPrompt(PromptJump),
    /// Labels the links on screen, for one to be opened by typing its label.
    Links,
}

impl NamedAction for TerminalAction {
    const NAMES: &'static [(&'static str, Self)] = &[
        ("copy-mode", Self::CopyMode),
        ("paste", Self::Paste),
        ("scroll-down", Self::Scroll(Scroll::StepDown)),
        ("scroll-up", Self::Scroll(Scroll::StepUp)),
        ("half-page-down", Self::Scroll(Scroll::HalfPageDown)),
        ("half-page-up", Self::Scroll(Scroll::HalfPageUp)),
        ("top", Self::Scroll(Scroll::Top)),
        ("bottom", Self::Scroll(Scroll::Bottom)),
        ("previous-prompt", Self::JumpToPrompt(PromptJump::Previous)),
        ("next-prompt", Self::JumpToPrompt(PromptJump::Next)),
        ("links", Self::Links),
    ];
}

/// The chords bound to terminal actions unless the user says otherwise.
pub fn terminal_bindings() -> Bindings<TerminalAction> {
    let bound = |modifiers, key, action| (Chord { modifiers, key }, action);
    Bindings::new(&[
        // Far from Ctrl+C on purpose: a chord a slip away from it would interrupt the program whose output was about to be copied.
        bound(ALT, "q", TerminalAction::CopyMode),
        bound(CMD, "v", TerminalAction::Paste),
        bound(ALT, "o", TerminalAction::Links),
        bound(ALT, "k", TerminalAction::Scroll(Scroll::StepUp)),
        bound(ALT, "j", TerminalAction::Scroll(Scroll::StepDown)),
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
    fn alt_q_starts_copy_mode_cmd_v_pastes_and_alt_o_labels_links() {
        let asked = |modifiers, key| terminal_bindings().action(Chord { modifiers, key });
        assert_eq!(asked(ALT, "q"), Some(TerminalAction::CopyMode));
        assert_eq!(asked(CMD, "v"), Some(TerminalAction::Paste));
        assert_eq!(asked(ALT, "o"), Some(TerminalAction::Links));
    }

    #[test]
    fn alt_with_the_scrolling_letters_of_a_page_scrolls() {
        for (key, scroll) in [
            ("k", Scroll::StepUp),
            ("j", Scroll::StepDown),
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
