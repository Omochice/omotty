//! The application rules that combine domain values, generic over the panes the UI supplies.
//!
//! Like the domain, nothing here may use egui, winit, felis or tokio.

pub mod call;
pub mod closed_columns;
pub mod column_finder;
pub mod copying;
pub mod dashboard;
pub mod drop_down;
#[cfg(test)]
mod fake_clipboard;
#[cfg(test)]
mod fake_default_browser;
#[cfg(test)]
mod fake_editor;
#[cfg(test)]
mod fake_notifier;
#[cfg(test)]
mod fake_page;
#[cfg(test)]
mod fake_strip_store;
#[cfg(test)]
mod fake_terminals;
pub mod link_hints;
pub mod notice;
pub mod page_control;
pub mod pane;
pub mod pointer;
pub mod restore;
pub mod settling;
pub mod strip_app;
pub mod terminal_control;
pub mod workspace;
