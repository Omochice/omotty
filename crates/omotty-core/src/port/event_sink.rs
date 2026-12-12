//! How adapters hand events to the app from other threads.

use crate::port::event::AppEvent;

/// Hands events to the app from any thread.
pub trait EventSink: Send + Sync + 'static {
    /// Hands `event` to the app.
    ///
    /// # Errors
    /// Fails once the app takes no more events.
    fn send(&self, event: AppEvent) -> Result<(), Disconnected>;
}

/// The app takes no more events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disconnected;
