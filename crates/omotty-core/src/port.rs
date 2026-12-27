//! The boundary between the app and the adapters around it, and the values that cross it.
//!
//! Like the domain, nothing here may use egui, winit, felis or tokio, so that the adapters depend on the app rather than the other way around.

pub mod clipboard;
pub mod column_request;
pub mod default_browser;
pub mod desktop;
pub mod editor;
pub mod event;
pub mod event_sink;
pub mod notifier;
pub mod pages;
pub mod strip_store;
pub mod terminals;
