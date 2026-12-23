//! How programs in terminals reach the window they run in: the socket the window listens on, and the command that speaks to it.

pub mod ask;
pub mod serve;
pub mod sockets;
mod wire;

pub use wire::{session_text, web_address};
