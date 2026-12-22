//! What a column showed, as far as it takes to show it again.

use crate::port::pages::Url;
use crate::port::terminals::Command;

/// What a column showed, as far as it takes to show it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedPane {
    /// The dashboard.
    Dashboard,
    /// A terminal.
    Terminal(SavedTerminal),
    /// The page at an address.
    Page(Url),
}

/// What a terminal showed, as far as it takes to show it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedTerminal {
    /// The daemon's id for its session.
    pub session: u128,
    /// The command it ran in place of a shell.
    pub command: Option<Command>,
}
