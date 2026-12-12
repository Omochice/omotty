//! The winit event loop as the place adapters hand their events to.

use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::{Disconnected, EventSink};
use winit::event_loop::EventLoopProxy;

use crate::UserEvent;

/// Wakes the winit event loop with each event.
pub struct EventLoopSink(pub EventLoopProxy<UserEvent>);

impl EventLoopSink {
    /// Wakes the loop for the browser engine to run its work on the main thread, which is no event of the app's rules.
    pub fn wake_servo(&self) {
        let _ = self.0.send_event(UserEvent::Servo);
    }
}

impl EventSink for EventLoopSink {
    fn send(&self, event: AppEvent) -> Result<(), Disconnected> {
        self.0
            .send_event(UserEvent::App(event))
            .map_err(|_| Disconnected)
    }
}
