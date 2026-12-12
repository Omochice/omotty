//! What reaches the app from outside its event loop.

use crate::domain::pane_id::PaneId;
use crate::domain::program_status::StatusEvent;
use crate::domain::working_dir::CwdChange;

/// What wakes the app's event loop from another thread.
#[derive(Debug)]
pub enum AppEvent {
    /// The felis session of the terminal in column `pane` changed.
    Terminal {
        /// The column of the terminal.
        pane: PaneId,
        /// What the session reported.
        event: SessionEvent,
    },
    /// The program status of some session changed.
    Status(StatusEvent),
    /// The working directory of some session changed.
    Cwd(CwdChange),
}

/// What the session of a terminal reports to the app.
#[derive(Debug)]
pub enum SessionEvent {
    /// The shadow screen changed and should be redrawn.
    Updated,
    /// The connection to the daemon ended; the payload explains why.
    Closed(String),
}
