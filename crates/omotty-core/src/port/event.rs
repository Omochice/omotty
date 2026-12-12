//! What reaches the app from outside its event loop.

use crate::domain::pane_id::PaneId;
use crate::domain::program_status::StatusEvent;
use crate::domain::working_dir::CwdChange;

/// What wakes the app's event loop from another thread.
#[derive(Debug)]
pub enum AppEvent {
    /// The shadow screen of some terminal changed and should be redrawn.
    Redraw,
    /// The connection of the terminal in column `pane` to the daemon ended.
    SessionClosed {
        /// The column of the terminal.
        pane: PaneId,
        /// Why the connection ended.
        reason: String,
    },
    /// The program status of some session changed.
    Status(StatusEvent),
    /// The working directory of some session changed.
    Cwd(CwdChange),
}
