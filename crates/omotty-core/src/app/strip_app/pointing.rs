//! What the pointer asks of the strip.

use super::{Pane, StripApp};
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::terminals::Terminals;

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Focuses the dashboard.
    pub fn focus_dashboard(&mut self) {
        self.workspace
            .focus_where(|pane| matches!(pane, Pane::Dashboard));
        self.dismiss_overlays_off_focus();
    }
}
