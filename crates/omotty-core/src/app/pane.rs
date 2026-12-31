//! What one column of the strip shows.

use std::path::PathBuf;

use crate::app::page_control::PageControl;
use crate::app::settling::Settling;
use crate::app::terminal_control::TerminalControl;
use crate::app::workspace::Facts;
use crate::domain::display_text;
use crate::domain::pane_id::PaneId;
use crate::port::pages::Page;
use crate::port::terminals::{Command, Start, Terminal};

/// What one column shows.
pub enum Pane<V, W> {
    /// A terminal.
    Terminal {
        /// Names the column in the events of the terminal's session.
        id: PaneId,
        /// The terminal itself.
        // Boxed because a terminal outweighs the dashboard marker many times over, and columns move on every insert and swap.
        view: Box<V>,
        /// The keys omotty answers to on the terminal, and the copy mode they start.
        // Boxed for the same reason.
        control: Box<TerminalControl>,
        /// Where its session came from.
        origin: Origin,
    },
    /// A web page.
    Page {
        /// Names the column in the events of the page.
        id: PaneId,
        /// The page itself.
        // Boxed for the same reason.
        view: Box<W>,
        /// The keys of the page and what they have open over it.
        // Boxed for the same reason.
        control: Box<PageControl>,
        /// Which terminal's program asked for the page, for the user to read until they press a key on it.
        asked_by: Option<String>,
        /// The page that opened it, which may be gone by now.
        opener: Option<PaneId>,
        /// Whether it has come through loading.
        settling: Settling,
    },
    /// The dashboard, whose state is kept in `StripApp` so that the column only says where it sits.
    Dashboard,
}

impl<V, W> Pane<V, W> {
    /// The page `view` in a column named `id`, with nothing open over it.
    pub(super) fn page(id: PaneId, view: W, asked_by: Option<String>) -> Self {
        Self::Page {
            id,
            view: Box::new(view),
            control: Box::default(),
            asked_by,
            opener: None,
            settling: Settling::default(),
        }
    }
}

impl<V: Terminal, W: Page> Pane<V, W> {
    pub(super) fn facts(&self) -> Facts {
        match self {
            Self::Terminal { .. } => Facts::Terminal {
                session: self.session(),
            },
            Self::Page { view, control, .. } => Facts::Page {
                title: control.title(view.as_ref()),
            },
            Self::Dashboard => Facts::Dashboard,
        }
    }

    pub(super) fn terminal_id(&self) -> Option<PaneId> {
        match self {
            Self::Terminal { id, .. } => Some(*id),
            Self::Page { .. } | Self::Dashboard => None,
        }
    }

    /// The session shown, from when it is asked for rather than from when the daemon has answered.
    pub(super) fn session(&self) -> Option<u128> {
        match self {
            Self::Terminal { view, origin, .. } => view.session().or(origin.session),
            Self::Page { .. } | Self::Dashboard => None,
        }
    }

    pub(super) fn id(&self) -> Option<PaneId> {
        match self {
            Self::Terminal { id, .. } | Self::Page { id, .. } => Some(*id),
            Self::Dashboard => None,
        }
    }
}

/// What omotty knows of the session of a terminal by itself, as the terminal knows only what the daemon has answered.
#[derive(Debug, Clone, Default)]
pub struct Origin {
    /// The session the terminal was to attach to.
    pub(super) session: Option<u128>,
    /// Whether the daemon did not have that session any more when the window started.
    pub(super) gone_before: bool,
    /// The command the session runs in place of a shell, as a program asked for.
    pub(super) command: Option<Command>,
    /// Whether the command is the editor that a text of a page is in, which no shell can stand in for.
    pub(super) edits: bool,
    /// Whether the command has ended, which leaves nothing to come back to.
    pub(super) ended: bool,
    /// The session of the command that ended, while its history is still being read, after which the session is to be ended.
    pub(super) unread: Option<u128>,
    /// The directory the command was started in, or the one the shell was last known to be in.
    // Kept apart from what the sessions report, because the daemon forgets a session it lost.
    pub(super) directory: Option<PathBuf>,
}

impl Origin {
    pub(super) fn of(start: &Start) -> Self {
        match start {
            Start::Create { cwd } => Self {
                directory: cwd.clone(),
                ..Self::default()
            },
            Start::Run { cwd, command } => Self {
                command: Some(command.clone()),
                directory: Some(cwd.clone()),
                ..Self::default()
            },
            Start::Attach(session) => Self {
                session: Some(*session),
                ..Self::default()
            },
        }
    }

    /// The command to offer to run again on a terminal under `control`, which lost it before it ended.
    pub(super) fn cut_off(&self, control: &TerminalControl) -> Option<&Command> {
        let gone = control.lost().is_some_and(|lost| !lost.may_go_on);
        self.command.as_ref().filter(|_| gone && !self.ended)
    }

    /// What to tell the user over a terminal under `control` that lost its session.
    pub fn notice(&self, control: &TerminalControl) -> Option<String> {
        let (None, Some(command), Some(lost)) =
            (control.reading(), self.cut_off(control), control.lost())
        else {
            return control.notice();
        };
        let words: Vec<&str> = std::iter::once(&command.program)
            .chain(&command.args)
            .map(String::as_str)
            .collect();
        let command = display_text::line(&words.join(" ")).unwrap_or_else(|| "it".to_owned());
        let reason = if self.gone_before {
            // Both, because the daemon forgets a session that ended while no window showed it, and every session when it ends itself.
            "the command ended, or the daemon did"
        } else {
            &lost.reason
        };
        let escape = if self.edits {
            "gives the edit up"
        } else {
            "starts a new shell"
        };
        Some(format!(
            "the session is gone: {reason} · Enter runs {command} again · Escape {escape}"
        ))
    }
}
