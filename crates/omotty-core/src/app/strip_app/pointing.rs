//! What the pointer asks of the strip.

use super::StripApp;
use crate::app::pane::Pane;
use crate::app::terminal_control::{Dropped, SelectStep, Spot, TerminalControl, Wheel};
use crate::domain::mouse_report::MouseAction;
use crate::domain::pane_id::PaneId;
use crate::domain::strip_keys::Modifiers;
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::terminals::{Terminal, Terminals};

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Focuses the dashboard.
    pub fn focus_dashboard(&mut self) {
        self.workspace
            .focus_where(|pane| matches!(pane, Pane::Dashboard));
        self.follow_focus();
    }

    /// Selects the row of the dashboard that stands for the terminal named `pane`.
    pub fn select_on_dashboard(&mut self, pane: PaneId) {
        self.dashboard.select(pane);
    }

    /// Turns the wheel over the terminal named `pane`, telling whether that did anything.
    ///
    /// Scrolling it says as much of the user having looked at it as typing into it.
    pub fn wheel_on_terminal(&mut self, pane: PaneId, wheel: Wheel) -> bool {
        self.look_at(pane, |view, control| control.wheel(view, wheel))
    }

    /// Takes one step towards a selection on the terminal named `pane`, telling whether that changed anything.
    pub fn select_on_terminal(&mut self, pane: PaneId, step: SelectStep) -> bool {
        self.look_at(pane, |view, control| control.select(view, step))
    }

    /// Types the path of a file dropped on the window into the focused terminal, telling whether it did.
    ///
    /// The user is told of a path that a terminal cannot be given, as it may be one of several dropped together.
    pub fn drop_file(&mut self, path: &str) -> bool {
        let focused = self.workspace.focused_mut();
        let Some(pane) = focused.and_then(|pane| pane.terminal_id()) else {
            return false;
        };
        let mut is_unsafe = false;
        let typed = self.look_at(pane, |view, control| {
            let dropped = control.drop_file(view, path);
            is_unsafe = dropped == Dropped::Unsafe;
            dropped == Dropped::Typed
        });
        if is_unsafe {
            self.notice.tell_soon(
                "the path of a dropped file holds control characters, so it was not typed"
                    .to_owned(),
            );
        }
        typed
    }

    /// Whether the presses and moves of the pointer over the terminal named `pane` are for its program.
    pub fn program_has_pointer(&mut self, pane: PaneId, modifiers: Modifiers) -> bool {
        self.terminal_mut(pane)
            .is_some_and(|(view, control)| control.program_has_pointer(view, modifiers))
    }

    /// Tells the program in the terminal named `pane` what the mouse did at `spot`.
    ///
    /// A press says as much of the user having looked at it as typing into it.
    pub fn report_mouse(
        &mut self,
        pane: PaneId,
        action: MouseAction,
        modifiers: Modifiers,
        spot: Spot,
    ) {
        let Some((view, control)) = self.terminal_mut(pane) else {
            return;
        };
        control.report_mouse(view, action, modifiers, spot);
        let session = view.session();
        if let (MouseAction::Press(_), Some(session)) = (action, session) {
            self.see(session);
        }
    }

    /// Has `act` act on the terminal named `pane`, and notes that the user has looked at it when `act` says that it did anything, which is handed on.
    fn look_at(
        &mut self,
        pane: PaneId,
        act: impl FnOnce(&mut T::Terminal, &mut TerminalControl) -> bool,
    ) -> bool {
        let Some((view, control)) = self.terminal_mut(pane) else {
            return false;
        };
        let acted = act(view, control);
        let session = view.session().filter(|_| acted);
        if let Some(session) = session {
            self.see(session);
        }
        acted
    }

    fn terminal_mut(&mut self, pane: PaneId) -> Option<(&mut T::Terminal, &mut TerminalControl)> {
        // In the workspace alone, as the pointer reaches nothing that is closed.
        let mut panes = self.workspace.panes_mut();
        match panes.find(|item| item.id() == Some(pane))? {
            Pane::Terminal { view, control, .. } => Some((view.as_mut(), control.as_mut())),
            Pane::Page { .. } | Pane::Dashboard => None,
        }
    }
}
