//! What reaches the app from outside its event loop.

use std::time::Instant;

use crate::domain::geometry::Rect;
use crate::domain::pane_id::PaneId;
use crate::domain::program_status::StatusEvent;
use crate::domain::working_dir::CwdChange;
use crate::port::column_request::ColumnRequest;
use crate::port::pages::{ClickablesRequest, FieldOutcome, FieldRequest};
use crate::port::terminals::SessionEnd;

/// What wakes the app's event loop from another thread.
#[derive(Debug)]
pub enum AppEvent {
    /// The shadow screen of some terminal or the frame of some page changed and should be redrawn.
    Redraw,
    /// The terminal in column `pane` follows its session no longer.
    SessionEnded {
        /// The column of the terminal.
        pane: PaneId,
        /// How that came about.
        end: SessionEnd,
    },
    /// The terminal in column `pane` read its history, which [`Terminal::take_history`](crate::port::terminals::Terminal::take_history) now hands over unless a snapshot was taken since it was asked for.
    HistoryRead {
        /// The column of the terminal.
        pane: PaneId,
    },
    /// The terminal in column `pane` is done reading everything `session` showed, which it was to keep.
    HistoryKept {
        /// The column of the terminal.
        pane: PaneId,
        /// The session that was read.
        session: u128,
        /// Whether [`Terminal::take_up_history`](crate::port::terminals::Terminal::take_up_history) has it now, or why it could not be read, for the user to read.
        read: Result<(), String>,
    },
    /// The program in the terminal of column `pane` wants `text` on the clipboard.
    ProgramCopied {
        /// The column of the terminal.
        pane: PaneId,
        /// What it wants there.
        text: String,
    },
    /// The program status of some session changed.
    Status(StatusEvent),
    /// A program sent a notification for the desktop, which is untrusted text.
    ProgramNotified {
        /// The session the program runs in.
        session: u128,
        /// What it titled the notification, if anything.
        title: Option<String>,
        /// What it said, which may be empty.
        body: String,
        /// When the daemon told of it.
        at: Instant,
    },
    /// The working directory of some session changed.
    Cwd(CwdChange),
    /// The page in column `pane` answered where its clickable elements are.
    Clickables {
        /// The column of the page.
        pane: PaneId,
        /// The request this answers.
        request: ClickablesRequest,
        /// The clickable elements, in device pixels from the page's top-left corner.
        targets: Vec<Rect>,
    },
    /// The page in column `pane` answered what the focused field holds.
    FieldRead {
        /// The column of the page.
        pane: PaneId,
        /// The request this answers.
        request: FieldRequest,
        /// The text of the field, or `None` when nothing that can be edited as text has the focus.
        text: Option<String>,
    },
    /// The page in column `pane` was given a text for the field read last.
    FieldWritten {
        /// The column of the page.
        pane: PaneId,
        /// What became of the text.
        outcome: FieldOutcome,
    },
    /// The page in column `opener` asks for a page next to it, as a link that names a new window does.
    PageRequested {
        /// The column of the page that asks.
        opener: PaneId,
    },
    /// A program in some terminal asks for a column next to it.
    ColumnRequested(ColumnRequest),
    /// The page in column `pane` closed itself, as a script calling `window.close` does, and shows nothing new from now on.
    PageClosed {
        /// The column of the page.
        pane: PaneId,
    },
}
