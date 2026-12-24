//! Who the keys go to.

use super::StripApp;
use crate::app::page_control::Overlay;
use crate::app::pane::Pane;
use crate::app::terminal_control::{Reading, TerminalControl};
use crate::domain::pane_id::PaneId;
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::terminals::Terminals;

/// What a key goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Listener {
    /// What finds a column by its name.
    Finder,
    /// A pane, or what is open over it.
    Pane {
        /// The name of the pane, of which the dashboard has none.
        pane: Option<PaneId>,
        over: Option<Over>,
    },
}

/// What takes the keys of the pane it is open over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Over {
    Prompt,
    Labels,
    CopyMode,
}

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// What the keys go to now.
    pub(super) fn listener(&self) -> Listener {
        if self.finder.is_some() {
            return Listener::Finder;
        }
        let focused = self.workspace.focused();
        Listener::Pane {
            pane: focused.and_then(Pane::id),
            over: focused.and_then(over),
        }
    }
}

fn over<V, W>(pane: &Pane<V, W>) -> Option<Over> {
    match pane {
        Pane::Terminal { control, .. } => over_terminal(control),
        Pane::Page { control, .. } => match control.overlay() {
            Overlay::Prompt { .. } => Some(Over::Prompt),
            Overlay::Hints { .. } => Some(Over::Labels),
            Overlay::None => None,
        },
        Pane::Dashboard => None,
    }
}

fn over_terminal(control: &TerminalControl) -> Option<Over> {
    match control.reading()? {
        Reading::CopyMode(copying) if copying.is_asking() => Some(Over::Prompt),
        Reading::CopyMode(_) => Some(Over::CopyMode),
        Reading::Links(_) => Some(Over::Labels),
    }
}
