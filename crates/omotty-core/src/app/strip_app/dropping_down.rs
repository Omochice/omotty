//! The terminal over the columns.

use super::{PaneOf, StripApp};
use crate::app::drop_down::Slot;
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

    /// Whether a terminal over the columns, in sight or not, shows `session`.
    pub(super) fn drops_down(&self, session: u128) -> bool {
        let shows = |pane: &PaneOf<T, P>| pane.session() == Some(session);
        self.workspace.drop_down().slot_where(shows).is_some()
    }

    /// Puts away the terminal over the columns, or brings up the editor left open or else the user's shell, which is started the first time.
    pub(super) fn toggle_drop_down(&mut self) -> Result<(), T::Error> {
        let drop_down = self.workspace.drop_down_mut();
        if drop_down.put_away()
            || drop_down.bring_up(Slot::Editor)
            || drop_down.bring_up(Slot::Shell)
        {
            return Ok(());
        }
        let cwd = self.new_shell_directory();
        let opened = self.terminal(Start::Create { cwd })?;
        self.workspace.drop_down_mut().open(Slot::Shell, opened);
        Ok(())
    }

    /// Ends the terminal over the columns in `slot`.
    pub(super) fn close_drop_down(&mut self, slot: Slot) {
        if let Some(closed) = self.workspace.drop_down_mut().close(slot) {
            self.release(closed);
        }
    }
}
