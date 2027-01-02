//! Shows web pages in columns through Servo.
//!
//! The app's rules speak to pages through the `Pages` and `Page` ports; what else is here is for the UI that paints the pages and routes the pointer to them.

mod after_input;
mod browser;
mod context;
mod editable_focus;
mod field_names;
mod keys;
#[cfg(target_os = "macos")]
mod metal_import;
mod scripts;
mod user_content;
mod web_page;

pub use browser::Browser;
pub use servo::Theme;
pub use web_page::{Button, WebPage, Wheel};
