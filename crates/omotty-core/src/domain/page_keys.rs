//! The Vim-like keys a page answers to while nothing on it takes text, in the manner of Surfingkeys.

use crate::domain::action_name::NamedAction;
use crate::domain::scroll::Scroll;
use crate::domain::sequences::{Sequences, Typed};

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

impl NamedAction for PageCommand {
    const NAMES: &'static [(&'static str, Self)] = &[
        ("scroll-down", Self::Scroll(Scroll::StepDown)),
        ("scroll-up", Self::Scroll(Scroll::StepUp)),
        ("half-page-down", Self::Scroll(Scroll::HalfPageDown)),
        ("half-page-up", Self::Scroll(Scroll::HalfPageUp)),
        ("top", Self::Scroll(Scroll::Top)),
        ("bottom", Self::Scroll(Scroll::Bottom)),
        ("back", Self::Back),
        ("forward", Self::Forward),
        ("reload", Self::Reload),
        ("open-address", Self::OpenAddress),
        ("hints", Self::Hints),
        ("search", Self::Search),
        ("next-match", Self::NextMatch),
        ("previous-match", Self::PreviousMatch),
        ("open-outside", Self::OpenOutside),
    ];
}

/// The key sequences bound to page commands unless the user says otherwise.
pub fn page_sequences() -> Sequences<PageCommand> {
    Sequences::new(&[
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
    ])
}

/// The keys typed towards a command that is not complete yet.
#[derive(Debug, Default)]
pub struct PageKeys {
    pending: String,
}

impl PageKeys {
    /// Takes the text one key typed, such as `"g"` or `"G"`, and says what it comes to in `bound` with the keys held from before.
    ///
    /// The key is held as well when it begins a sequence, for the next one to go on from.
    pub fn press(&mut self, bound: &Sequences<PageCommand>, text: &str) -> Typed<PageCommand> {
        let typed = std::mem::take(&mut self.pending) + text;
        let outcome = bound.typed(&typed);
        if outcome == Typed::Begun {
            self.pending = typed;
        }
        outcome
    }

    /// Forgets a half-typed command, as Escape does.
    pub fn cancel(&mut self) {
        self.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys of a page with the sequences they are bound to from the start.
    #[derive(Default)]
    struct Keyboard(PageKeys);

    impl Keyboard {
        fn press(&mut self, text: &str) -> Typed<PageCommand> {
            self.0.press(&page_sequences(), text)
        }

        fn cancel(&mut self) {
            self.0.cancel();
        }
    }

    #[test]
    fn a_single_key_runs_its_command() {
        let mut keys = Keyboard::default();
        assert_eq!(
            keys.press("j"),
            Typed::Complete(PageCommand::Scroll(Scroll::StepDown))
        );
        assert_eq!(
            keys.press("G"),
            Typed::Complete(PageCommand::Scroll(Scroll::Bottom))
        );
    }

    #[test]
    fn the_first_key_of_a_sequence_is_held_until_the_sequence_completes() {
        let mut keys = Keyboard::default();
        assert_eq!(keys.press("g"), Typed::Begun);
        assert_eq!(
            keys.press("g"),
            Typed::Complete(PageCommand::Scroll(Scroll::Top))
        );
    }

    #[test]
    fn sequences_that_begin_alike_are_told_apart_by_their_last_key() {
        let mut keys = Keyboard::default();
        assert_eq!(keys.press("g"), Typed::Begun);
        assert_eq!(keys.press("x"), Typed::Complete(PageCommand::OpenOutside));
    }

    #[test]
    fn a_sequence_broken_off_starts_over() {
        let mut keys = Keyboard::default();
        assert_eq!(keys.press("g"), Typed::Begun);
        assert_eq!(keys.press("z"), Typed::Unbound);
        assert_eq!(
            keys.press("j"),
            Typed::Complete(PageCommand::Scroll(Scroll::StepDown))
        );
    }

    #[test]
    fn cancelling_forgets_the_held_key() {
        let mut keys = Keyboard::default();
        keys.press("g");
        keys.cancel();
        assert_eq!(
            keys.press("j"),
            Typed::Complete(PageCommand::Scroll(Scroll::StepDown))
        );
    }

    #[test]
    fn keys_without_a_command_belong_to_the_page() {
        let mut keys = Keyboard::default();
        assert_eq!(keys.press("x"), Typed::Unbound);
        assert_eq!(keys.press(" "), Typed::Unbound);
    }
}
