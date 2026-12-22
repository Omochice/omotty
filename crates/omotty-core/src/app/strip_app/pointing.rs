//! What the pointer asks of the strip.

use super::{Pane, StripApp};
use crate::app::terminal_control::Wheel;
use crate::domain::pane_id::PaneId;
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::terminals::{Terminal, Terminals};

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Focuses the dashboard.
    pub fn focus_dashboard(&mut self) {
        self.workspace
            .focus_where(|pane| matches!(pane, Pane::Dashboard));
        self.dismiss_overlays_off_focus();
    }

    /// Selects the row of the dashboard that stands for the column named `pane`.
    pub fn select_on_dashboard(&mut self, pane: PaneId) {
        self.dashboard.select(pane);
    }

    /// Turns the wheel over the terminal named `pane`, telling whether that did anything.
    ///
    /// Scrolling it says as much of the user having looked at it as typing into it.
    pub fn wheel_on_terminal(&mut self, pane: PaneId, wheel: Wheel) -> bool {
        let wheeled = self.workspace.strip_mut().items_mut().find_map(|item| {
            let Pane::Terminal {
                id, view, control, ..
            } = item
            else {
                return None;
            };
            (*id == pane && control.wheel(view.as_mut(), wheel)).then(|| view.session())
        });
        if let Some(Some(session)) = wheeled {
            self.see(session);
        }
        wheeled.is_some()
    }
}
