//! The program the user writes longer text in.

use std::path::PathBuf;

use crate::port::terminals::Command;

/// A text laid out for the user's editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// The file that holds it.
    pub path: PathBuf,
    /// What opens the editor on it in a terminal, and ends when the user is done.
    pub command: Command,
}

/// Gives text to the user's editor and takes it back.
pub trait Editor {
    /// Lays out `text` for the editor.
    ///
    /// # Errors
    /// Fails with a reason for the user to read.
    fn begin(&mut self, text: &str) -> Result<Draft, String>;

    /// The text of `draft` as the editor saved it last.
    ///
    /// # Errors
    /// Fails with a reason for the user to read, which names the file.
    fn read(&self, draft: &Draft) -> Result<String, String>;

    /// Removes `draft` and whatever the editor left beside it.
    fn discard(&mut self, draft: Draft);
}
