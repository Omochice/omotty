//! Turns winit's view of a key press into the toolkit-free input a terminal encodes for its PTY.

use omotty_core::domain::pty_keys::{Key, KeyInput};
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};

use crate::input::chord::modifiers;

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

#[cfg(test)]
mod tests {
    use omotty_core::domain::strip_keys::Modifiers;

    use super::*;

    #[test]
    fn named_keys_become_the_keys_the_pty_encoding_knows() {
        let cases = [
            (NamedKey::Enter, Key::Enter),
            (NamedKey::Backspace, Key::Backspace),
            (NamedKey::Tab, Key::Tab),
            (NamedKey::Escape, Key::Escape),
            (NamedKey::ArrowUp, Key::ArrowUp),
            (NamedKey::ArrowDown, Key::ArrowDown),
            (NamedKey::ArrowRight, Key::ArrowRight),
            (NamedKey::ArrowLeft, Key::ArrowLeft),
            (NamedKey::Space, Key::Space),
        ];
        for (named, expected) in cases {
            let input = key_input(&WinitKey::Named(named), None, ModifiersState::empty());
            assert_eq!(input.key, expected, "{named:?}");
        }
    }

    #[test]
    fn a_named_key_the_encoding_does_not_know_is_other() {
        let input = key_input(
            &WinitKey::Named(NamedKey::F1),
            None,
            ModifiersState::empty(),
        );
        assert_eq!(input.key, Key::Other);
    }

    #[test]
    fn a_character_keeps_its_text_and_modifiers() {
        let input = key_input(
            &WinitKey::Character("c".into()),
            Some("c"),
            ModifiersState::CONTROL | ModifiersState::SUPER,
        );
        assert_eq!(
            input,
            KeyInput {
                key: Key::Character("c".to_owned()),
                text: Some("c".to_owned()),
                modifiers: Modifiers {
                    control: true,
                    platform: true,
                    ..Modifiers::default()
                },
            }
        );
    }
}
