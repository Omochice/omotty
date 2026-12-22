//! What the user can have otherwise than omotty has it from the start.

use url::Url;

use crate::domain::bindings::Bindings;
use crate::domain::copy_mode_keys::{CopyCommand, copy_bindings};
use crate::domain::page_keys::{PageCommand, page_sequences};
use crate::domain::sequences::Sequences;
use crate::domain::strip_keys::{StripAction, strip_bindings};
use crate::domain::terminal_keys::{TerminalAction, terminal_bindings};

const DEFAULT_HOME: &str = "https://duckduckgo.com/";

/// What the user chose, or omotty's own choice where they chose nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The page a new page column opens on.
    pub home: Url,
    /// Which keys ask for what.
    pub keys: Keys,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            home: Url::parse(DEFAULT_HOME).expect("the default home is a valid URL"),
            keys: Keys::default(),
        }
    }
}

/// The keys omotty answers to, by where they work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys {
    /// Everywhere, ahead of all others.
    pub strip: Bindings<StripAction>,
    /// On a terminal.
    pub terminal: Bindings<TerminalAction>,
    /// On a page.
    pub page: Sequences<PageCommand>,
    /// In the copy mode of a terminal.
    pub copy_mode: Bindings<CopyCommand>,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            strip: strip_bindings(),
            terminal: terminal_bindings(),
            page: page_sequences(),
            copy_mode: copy_bindings(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_home_is_an_address() {
        assert_eq!(Settings::default().home.as_str(), DEFAULT_HOME);
    }
}
