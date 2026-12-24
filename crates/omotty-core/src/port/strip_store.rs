//! Where the columns of a window are kept for its next start.

use std::path::PathBuf;

use crate::domain::strip::Column;
use crate::port::pages::Url;
use crate::port::terminals::Command;

/// What a column showed, as far as it takes to show it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedPane {
    /// The dashboard.
    Dashboard,
    /// A terminal.
    Terminal(SavedTerminal),
    /// A page.
    Page(SavedPage),
}

impl SavedPane {
    /// A terminal of which nothing but its `session` is known.
    pub fn attached_to(session: u128) -> Self {
        Self::Terminal(SavedTerminal::of(session))
    }
}

/// What a terminal showed, as far as it takes to show it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedTerminal {
    /// The daemon's id for its session.
    pub session: u128,
    /// The command it ran in place of a shell.
    pub command: Option<Command>,
    /// The directory to start in once the session is gone, as far as one is known.
    pub directory: Option<PathBuf>,
}

impl SavedTerminal {
    /// A terminal of which nothing but its `session` is known.
    pub fn of(session: u128) -> Self {
        Self {
            session,
            command: None,
            directory: None,
        }
    }
}

/// What a page showed, as far as it takes to show it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPage {
    /// The address it was at.
    pub url: Url,
    /// Whether it had come through loading, which one that brought the window down had not.
    pub settled: bool,
}

/// The strip of a window as it is kept.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedStrip {
    /// The columns in strip order.
    pub columns: Vec<Column<SavedPane>>,
    /// The position of the focused column among `columns`.
    pub focused: usize,
    /// The terminal over the columns, in sight or not.
    pub drop_down: Option<SavedTerminal>,
    /// The closed terminals whose sessions the window is about to end.
    pub closing: Vec<SavedTerminal>,
}

impl SavedStrip {
    /// Every session the window has a say in.
    pub fn sessions(&self) -> impl Iterator<Item = u128> {
        let shown = self.columns.iter().filter_map(|column| match &column.item {
            SavedPane::Terminal(terminal) => Some(terminal.session),
            SavedPane::Dashboard | SavedPane::Page(_) => None,
        });
        let others = self.drop_down.iter().chain(&self.closing);
        shown.chain(others.map(|terminal| terminal.session))
    }
}

/// What earlier windows left behind.
#[derive(Debug, Default)]
pub struct Recalled {
    /// The strips of windows that are gone, which no other window recalls as well.
    pub strips: Vec<SavedStrip>,
    /// The sessions of the windows still open.
    pub elsewhere: Vec<u128>,
    /// What went wrong, for the user to read.
    pub problems: Vec<String>,
}

/// Keeps the strip of one window for the next start.
pub trait StripStore {
    /// Hands out what earlier windows left behind.
    ///
    /// It stays kept until [`Self::keep`] first succeeds, so that a start that comes to nothing loses none of it.
    fn recall(&mut self) -> Recalled;

    /// Keeps `strip` in place of what was kept before.
    ///
    /// # Errors
    /// Fails with a reason for the user to read, leaving what was kept before.
    fn keep(&mut self, strip: &SavedStrip) -> Result<(), String>;
}
