//! The Vim-like keys a page answers to while nothing on it takes text, in the manner of Surfingkeys.

use crate::domain::action_name::name_actions;
use crate::domain::bindings::Bindings;
use crate::domain::scroll::Scroll;
use crate::domain::sequences::Sequences;
use crate::domain::strip_keys::{ALT, Chord};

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
    /// Opens the text of the focused field in the user's editor.
    EditField,
}

name_actions!(PageCommand {
    Scroll(Scroll::StepDown) => "scroll-down",
    Scroll(Scroll::StepUp) => "scroll-up",
    Scroll(Scroll::HalfPageDown) => "half-page-down",
    Scroll(Scroll::HalfPageUp) => "half-page-up",
    Scroll(Scroll::Top) => "top",
    Scroll(Scroll::Bottom) => "bottom",
    Back => "back",
    Forward => "forward",
    Reload => "reload",
    OpenAddress => "open-address",
    Hints => "hints",
    Search => "search",
    NextMatch => "next-match",
    PreviousMatch => "previous-match",
    OpenOutside => "open-outside",
    EditField => "edit-field",
});

/// The keys that ask for page commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageKeys {
    /// Those that go by the text they type, one after another.
    pub typed: Sequences<PageCommand>,
    /// Those that go by the modifiers held with them, each by itself.
    pub pressed: Bindings<PageCommand>,
}

impl Default for PageKeys {
    fn default() -> Self {
        Self {
            typed: page_sequences(),
            // Held with Alt, as every other key belongs to the field while it has the focus.
            pressed: Bindings::new(&[(
                Chord {
                    modifiers: ALT,
                    key: "e",
                },
                PageCommand::EditField,
            )]),
        }
    }
}

fn page_sequences() -> Sequences<PageCommand> {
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
