//! The terminal over the columns.

use super::{Pane, PaneOf, StripApp};
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::terminals::{Start, Terminals};

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// The terminal over the columns while it is in sight.
    pub fn drop_down(&self) -> Option<&PaneOf<T, P>> {
        self.workspace.drop_down().shown()
    }

    /// The terminal over the columns while it is in sight, for painting.
    pub fn drop_down_mut(&mut self) -> Option<&mut PaneOf<T, P>> {
        self.workspace.drop_down_mut().shown_mut()
    }

    /// Whether the terminal over the columns, in sight or not, shows `session`.
    pub(super) fn drops_down(&self, session: u128) -> bool {
        self.workspace.drop_down().held().and_then(Pane::session) == Some(session)
    }

    /// Brings up the terminal over the columns, which starts on a new shell the first time, or puts it away.
    pub(super) fn toggle_drop_down(&mut self) -> Result<(), T::Error> {
        let drop_down = self.workspace.drop_down_mut();
        if drop_down.put_away() || drop_down.bring_up() {
            return Ok(());
        }
        let cwd = self.new_shell_directory();
        let opened = self.terminal(Start::Create { cwd })?;
        self.workspace.drop_down_mut().open(opened);
        Ok(())
    }

    /// Ends the terminal over the columns.
    pub(super) fn close_drop_down(&mut self) {
        if let Some(closed) = self.workspace.drop_down_mut().close() {
            self.release(closed);
        }
    }
}
