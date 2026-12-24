//! The felis daemon as omotty reaches it: the sessions of its terminals, the feeds of what every session reports, and the sessions left from the last run.
//!
//! Kept in a crate of its own so that Cargo refuses any use of winit, egui or wgpu here; events reach the app only through the core crate's event sink.

pub mod cwd_feed;
pub mod daemon;
mod dial;
mod feed;
pub mod history;
pub mod kept;
pub mod key_event;
mod link;
pub mod marked_links;
mod mouse_event;
pub mod notification_feed;
mod observer;
mod pager_key;
pub mod screen_text;
pub mod session;
pub mod status_feed;
mod viewport;
