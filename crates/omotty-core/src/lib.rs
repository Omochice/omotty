//! The rules of omotty, kept in a crate of their own so that Cargo refuses any use of egui, winit, felis or tokio here.

pub mod app;
pub mod domain;
pub mod port;
