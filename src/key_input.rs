//! Turns winit's view of a key press into the toolkit-free input a terminal encodes for its PTY.

use omotty_core::domain::pty_keys::{Key, KeyInput};
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};

use crate::chord::modifiers;

/// The input `key`, producing `text`, makes with the modifiers in `state`.
///
/// `key` should be the logical key, so that the keyboard layout and Shift have already been applied to it.
pub fn key_input(key: &WinitKey, text: Option<&str>, state: ModifiersState) -> KeyInput {
    KeyInput {
        key: pty_key(key),
        text: text.map(str::to_owned),
        modifiers: modifiers(state),
    }
}

fn pty_key(key: &WinitKey) -> Key {
    match key {
        WinitKey::Named(NamedKey::Enter) => Key::Enter,
        WinitKey::Named(NamedKey::Backspace) => Key::Backspace,
        WinitKey::Named(NamedKey::Tab) => Key::Tab,
        WinitKey::Named(NamedKey::Escape) => Key::Escape,
        WinitKey::Named(NamedKey::ArrowUp) => Key::ArrowUp,
        WinitKey::Named(NamedKey::ArrowDown) => Key::ArrowDown,
        WinitKey::Named(NamedKey::ArrowRight) => Key::ArrowRight,
        WinitKey::Named(NamedKey::ArrowLeft) => Key::ArrowLeft,
        WinitKey::Named(NamedKey::Space) => Key::Space,
        WinitKey::Character(text) => Key::Character(text.to_string()),
        _ => Key::Other,
    }
}
