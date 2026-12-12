//! The winit event loop as the place adapters hand their events to.

use omotty_core::port::event::AppEvent;
use omotty_core::port::event_sink::{Disconnected, EventSink};
use winit::event_loop::EventLoopProxy;

use crate::UserEvent;

/// Wakes the winit event loop with each event.
pub struct EventLoopSink(pub EventLoopProxy<UserEvent>);

impl EventSink for EventLoopSink {
    fn send(&self, event: AppEvent) -> Result<(), Disconnected> {
        self.0
            .send_event(UserEvent::App(event))
            .map_err(|_| Disconnected)
    }
}
