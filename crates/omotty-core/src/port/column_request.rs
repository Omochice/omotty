//! What a program running in a terminal asks the app to open next to that terminal.

use std::fmt;
use std::time::Instant;

use crate::port::pages::Url;
use crate::port::terminals::Start;

/// A program asking for a column.
#[derive(Debug)]
pub struct ColumnRequest {
    /// The session of the terminal the program says it runs in.
    pub asker: u128,
    /// What the column is to show.
    pub wanted: Wanted,
    /// Until when the program waits for the answer.
    pub until: Instant,
    /// Where the answer goes.
    pub reply: Reply,
}

/// What a requested column is to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    /// The page at an address.
    Page(Url),
    /// A terminal.
    Terminal(Start),
}

/// What became of a [`ColumnRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The column is there.
    Opened {
        /// The session of its terminal, or nothing when it shows a page.
        session: Option<u128>,
    },
    /// No column shows the terminal that asks.
    NotHere,
    /// Programs have as many columns open as they may.
    TooMany,
    /// What the column was to show could not be opened, for the reason given.
    Failed(String),
    /// The column of the terminal was closed before its session was known.
    Closed,
    /// The column is there, but the program waits no longer and the session of the terminal is not known yet.
    Starting,
}

/// Takes the one answer to a [`ColumnRequest`] back to the program that made it.
///
/// Dropped without an answer when the app ends before there is one.
pub struct Reply(Box<dyn FnOnce(Answer) + Send>);

impl Reply {
    /// Has `deliver` take the answer.
    pub fn new(deliver: impl FnOnce(Answer) + Send + 'static) -> Self {
        Self(Box::new(deliver))
    }

    /// Answers the request.
    pub fn send(self, answer: Answer) {
        (self.0)(answer);
    }
}

impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Reply")
    }
}
