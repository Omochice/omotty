//! Files dropped on a terminal.

use super::TerminalControl;
use crate::domain::scroll::Scroll;
use crate::domain::shell_word::shell_word;
use crate::port::terminals::Terminal;

impl TerminalControl {
    /// Types `path` into `terminal` for a shell to read, with a space after it for whatever comes next, telling whether it did.
    ///
    /// A terminal held still for reading goes on, so that the path shows.
    /// One without its session has nothing to type into.
    pub fn drop_file(&mut self, terminal: &impl Terminal, path: &str) -> bool {
        if self.lost.is_some() {
            return false;
        }
        self.leave();
        terminal.scroll(Scroll::Bottom);
        // No path comes near the length a paste may not have.
        terminal.paste(format!("{} ", shell_word(path))).is_ok()
    }
}
