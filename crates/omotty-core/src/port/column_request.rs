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

impl ColumnRequest {
    /// The request as long as the program still waits for the answer `now`, and otherwise nothing, once the program was told why.
    pub fn unless_late(self, now: Instant) -> Option<Self> {
        if self.until <= now {
            let reason = "the window was busy for too long".to_owned();
            self.reply.send(Answer::Failed(reason));
            return None;
        }
        Some(self)
    }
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, TryRecvError, channel};
    use std::time::Duration;

    use super::*;

    /// A program that waits for a page until `until`, and where it hears the answer.
    fn waiting(until: Instant) -> (ColumnRequest, Receiver<Answer>) {
        let (answer, answered) = channel();
        let request = ColumnRequest {
            asker: 4,
            wanted: Wanted::Page(Url::parse("https://example.test/").unwrap()),
            until,
            reply: Reply::new(move |said| answer.send(said).unwrap()),
        };
        (request, answered)
    }

    #[test]
    fn a_program_that_waits_no_longer_is_told_so_and_asks_for_nothing() {
        let now = Instant::now();
        let (late, answered) = waiting(now);
        assert!(late.unless_late(now).is_none());
        assert!(matches!(answered.try_recv(), Ok(Answer::Failed(_))));
    }

    #[test]
    fn a_program_that_still_waits_gets_no_answer_before_there_is_one() {
        let now = Instant::now();
        let (request, answered) = waiting(now + Duration::from_secs(1));
        let request = request.unless_late(now);
        assert!(request.is_some());
        assert_eq!(answered.try_recv(), Err(TryRecvError::Empty));
    }
}
