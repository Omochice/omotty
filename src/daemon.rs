//! The local felis daemon as the terminals of a window reach it.

use std::sync::Arc;
use std::time::Duration;

use omotty_core::domain::pane_id::PaneId;
use omotty_core::port::event_sink::EventSink;
use omotty_core::port::terminals::Start;

use crate::session::{self, Session};

/// The runtime the felis connections run on, where their events go, and the destroy requests still under way.
pub struct Daemon {
    runtime: tokio::runtime::Handle,
    events: Arc<dyn EventSink>,
    /// Destroy requests of closed columns, kept so that quitting waits for them rather than dropping them with the runtime.
    destroying: Vec<tokio::task::JoinHandle<()>>,
}

impl Daemon {
    /// Reaches the daemon with connections run on `runtime`, whose events go to `events`.
    pub fn new(runtime: tokio::runtime::Handle, events: Arc<dyn EventSink>) -> Self {
        Self {
            runtime,
            events,
            destroying: Vec::new(),
        }
    }

    /// The ids of the sessions omotty left running in the daemon when it last quit, oldest first.
    ///
    /// Blocks until the daemon answers or gives up waiting on it; a failure is logged and leaves no session to reattach.
    // A daemon that cannot be listed costs only the old sessions, so the app still starts with a new terminal.
    pub fn parked_sessions(&self) -> Vec<u128> {
        let listing = self.runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(2), session::parked_sessions()).await
        });
        match listing {
            Ok(Ok(parked)) => parked,
            Ok(Err(err)) => {
                eprintln!("omotty: reattach the old sessions: {err:#}");
                Vec::new()
            }
            Err(_) => {
                eprintln!("omotty: reattach the old sessions: the daemon did not answer in time");
                Vec::new()
            }
        }
    }

    /// Creates or attaches a session of `rows` by `cols` cells as `start` says, whose events name `pane`.
    pub fn session(&self, pane: PaneId, start: Start, rows: u16, cols: u16) -> Session {
        Session::spawn(&self.runtime, self.events.clone(), pane, start, rows, cols)
    }

    /// Asks the daemon to end `session` and its shell, keeping the request for [`Self::wait_for_destroys`].
    pub fn destroy(&mut self, session: &Session) {
        self.destroying.retain(|task| !task.is_finished());
        self.destroying.extend(session.destroy());
    }

    /// Waits for the destroy requests still under way, giving up once a second has passed.
    pub fn wait_for_destroys(self) {
        join_within(&self.runtime, self.destroying, Duration::from_secs(1));
    }
}

/// Waits on `runtime` for `tasks` to finish, giving up once `limit` has passed.
fn join_within(
    runtime: &tokio::runtime::Handle,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    limit: Duration,
) {
    // The timeout is built inside the future, because building it needs the runtime's timer and the caller is outside the runtime.
    runtime.block_on(async move {
        let _ = tokio::time::timeout(limit, async move {
            for task in tasks {
                let _ = task.await;
            }
        })
        .await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_from_outside_the_runtime_lets_the_tasks_finish() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let task = runtime.spawn(async move {
            done_tx.send(()).unwrap();
        });
        join_within(runtime.handle(), vec![task], Duration::from_secs(1));
        assert!(done_rx.try_recv().is_ok());
    }
}
