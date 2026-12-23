//! The Vim-like keys a page answers to while nothing on it takes text, in the manner of Surfingkeys.

/// How far a page is asked to scroll, in steps the page sizes itself, because only it knows its height and its CSS pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    /// Down by one step, as `j` does.
    StepDown,
    /// Up by one step, as `k` does.
    StepUp,
    /// Down by half the page's height.
    HalfPageDown,
    /// Up by half the page's height.
    HalfPageUp,
    /// To the top.
    Top,
    /// To the bottom.
    Bottom,
}

/// What a key sequence asks of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageCommand {
    /// Scrolls the page.
    Scroll(Scroll),
    /// Goes back in history.
    Back,
    /// Goes forward in history.
    Forward,
    /// Loads the page again.
    Reload,
    /// Asks for an address to load.
    OpenAddress,
    /// Labels what can be clicked, to pick one by typing its label.
    Hints,
    /// Asks for text to find on the page.
    Search,
    /// Selects the next match of the last search.
    NextMatch,
    /// Selects the previous match of the last search.
    PreviousMatch,
    /// Opens the page's address in the machine's default browser.
    OpenOutside,
}

const BINDINGS: &[(&str, PageCommand)] = &[
    ("j", PageCommand::Scroll(Scroll::StepDown)),
    ("k", PageCommand::Scroll(Scroll::StepUp)),
    ("d", PageCommand::Scroll(Scroll::HalfPageDown)),
    ("u", PageCommand::Scroll(Scroll::HalfPageUp)),
    ("gg", PageCommand::Scroll(Scroll::Top)),
    ("G", PageCommand::Scroll(Scroll::Bottom)),
    ("H", PageCommand::Back),
    ("L", PageCommand::Forward),
    ("r", PageCommand::Reload),
    ("o", PageCommand::OpenAddress),
    ("f", PageCommand::Hints),
    ("/", PageCommand::Search),
    ("n", PageCommand::NextMatch),
    ("N", PageCommand::PreviousMatch),
    ("gx", PageCommand::OpenOutside),
];

/// What one typed key came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOutcome {
    /// The keys typed so far complete a command.
    Command(PageCommand),
    /// The keys typed so far begin a command, so the key is held back from the page.
    Pending,
    /// No command starts this way, so the key belongs to the page.
    Unbound,
}

/// The keys typed towards a command that is not complete yet.
#[derive(Debug, Default)]
pub struct PageKeys {
    pending: String,
}

impl PageKeys {
    /// Takes the text one key typed, such as `"g"` or `"G"`.
    pub fn press(&mut self, text: &str) -> KeyOutcome {
        let typed = std::mem::take(&mut self.pending) + text;
        if let Some(&(_, command)) = BINDINGS.iter().find(|(keys, _)| *keys == typed) {
            return KeyOutcome::Command(command);
        }
        if BINDINGS.iter().any(|(keys, _)| keys.starts_with(&typed)) {
            self.pending = typed;
            return KeyOutcome::Pending;
        }
        KeyOutcome::Unbound
    }

    /// Forgets a half-typed command, as Escape does.
    pub fn cancel(&mut self) {
        self.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_key_runs_its_command() {
        let mut keys = PageKeys::default();
        assert_eq!(
            keys.press("j"),
            KeyOutcome::Command(PageCommand::Scroll(Scroll::StepDown))
        );
        assert_eq!(
            keys.press("G"),
            KeyOutcome::Command(PageCommand::Scroll(Scroll::Bottom))
        );
    }

    #[test]
    fn the_first_key_of_a_sequence_is_held_until_the_sequence_completes() {
        let mut keys = PageKeys::default();
        assert_eq!(keys.press("g"), KeyOutcome::Pending);
        assert_eq!(
            keys.press("g"),
            KeyOutcome::Command(PageCommand::Scroll(Scroll::Top))
        );
    }

    #[test]
    fn sequences_that_begin_alike_are_told_apart_by_their_last_key() {
        let mut keys = PageKeys::default();
        assert_eq!(keys.press("g"), KeyOutcome::Pending);
        assert_eq!(
            keys.press("x"),
            KeyOutcome::Command(PageCommand::OpenOutside)
        );
    }

    #[test]
    fn a_sequence_broken_off_starts_over() {
        let mut keys = PageKeys::default();
        assert_eq!(keys.press("g"), KeyOutcome::Pending);
        assert_eq!(keys.press("z"), KeyOutcome::Unbound);
        assert_eq!(
            keys.press("j"),
            KeyOutcome::Command(PageCommand::Scroll(Scroll::StepDown))
        );
    }

    #[test]
    fn cancelling_forgets_the_held_key() {
        let mut keys = PageKeys::default();
        keys.press("g");
        keys.cancel();
        assert_eq!(
            keys.press("j"),
            KeyOutcome::Command(PageCommand::Scroll(Scroll::StepDown))
        );
    }

    #[test]
    fn keys_without_a_command_belong_to_the_page() {
        let mut keys = PageKeys::default();
        assert_eq!(keys.press("x"), KeyOutcome::Unbound);
        assert_eq!(keys.press(" "), KeyOutcome::Unbound);
    }
}
