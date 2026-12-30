//! Files dropped on a terminal.

use super::TerminalControl;
use crate::domain::scroll::Scroll;
use crate::domain::shell_word::shell_word;
use crate::port::terminals::Terminal;

/// What came of a file dropped on a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropped {
    /// Its path was typed.
    Typed,
    /// Its path holds control characters, which could press keys.
    Unsafe,
    /// The terminal has no session to type into.
    Nowhere,
}

impl TerminalControl {
    /// Types `path` into `terminal` for a shell to read, with a space after it for whatever comes next, unless there is a reason not to.
    ///
    /// A terminal held still for reading goes on, so that the path shows.
    pub fn drop_file(&mut self, terminal: &impl Terminal, path: &str) -> Dropped {
        if self.lost.is_some() {
            return Dropped::Nowhere;
        }
        // Quoting does not help against those, as a shell that does not tell a paste from typing takes them for keys, such as the one that clears the line, before it reads any quotes.
        if path.contains(char::is_control) {
            return Dropped::Unsafe;
        }
        self.leave();
        terminal.scroll(Scroll::Bottom);
        // Not refused, as no path comes near the length a paste may not have.
        let _ = terminal.paste(format!("{} ", shell_word(path)));
        Dropped::Typed
    }
}
