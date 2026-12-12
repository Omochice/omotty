//! Turns winit's view of a key going down or up into the toolkit-free values the app routes and a terminal encodes for its PTY.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use omotty_core::domain::key_stroke::{KeyCode, KeyStroke};
use omotty_core::domain::pty_keys::{Key, KeyInput};
use winit::event::KeyEvent;
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey, PhysicalKey};
use winit::platform::scancode::PhysicalKeyExtScancode as _;

use crate::input::chord::modifiers;

/// The stroke `event` reports, down or up, with the modifiers in `state`.
pub fn key_stroke(event: &KeyEvent, state: ModifiersState) -> KeyStroke {
    KeyStroke {
        input: key_input(&event.logical_key, event.text.as_deref(), state),
        code: key_code(event.physical_key),
        pressed: event.state.is_pressed(),
        repeat: event.repeat,
    }
}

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

/// Names `key` by its scancode, or by a hash of it for a key the platform has no scancode for.
///
/// The hash only has to stay the same for the same key while the app runs, so that its release finds its press.
fn key_code(key: PhysicalKey) -> KeyCode {
    let code = key.to_scancode().unwrap_or_else(|| {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        hasher.finish() as u32
    });
    KeyCode(code)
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
        WinitKey::Named(NamedKey::Home) => Key::Home,
        WinitKey::Named(NamedKey::End) => Key::End,
        WinitKey::Named(NamedKey::PageUp) => Key::PageUp,
        WinitKey::Named(NamedKey::PageDown) => Key::PageDown,
        WinitKey::Named(NamedKey::Delete) => Key::Delete,
        WinitKey::Named(NamedKey::Shift) => Key::Shift,
        WinitKey::Named(NamedKey::Control) => Key::Control,
        WinitKey::Named(NamedKey::Alt) => Key::Alt,
        WinitKey::Named(NamedKey::Super) => Key::Meta,
        WinitKey::Character(text) => Key::Character(text.to_string()),
        _ => Key::Other,
    }
}

#[cfg(test)]
mod tests {
    use omotty_core::domain::strip_keys::Modifiers;
    use winit::keyboard::{KeyCode as WinitKeyCode, NativeKeyCode};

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
    fn navigation_and_modifier_keys_are_named_for_pages() {
        let cases = [
            (NamedKey::Home, Key::Home),
            (NamedKey::End, Key::End),
            (NamedKey::PageUp, Key::PageUp),
            (NamedKey::PageDown, Key::PageDown),
            (NamedKey::Delete, Key::Delete),
            (NamedKey::Shift, Key::Shift),
            (NamedKey::Control, Key::Control),
            (NamedKey::Alt, Key::Alt),
            (NamedKey::Super, Key::Meta),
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

    #[test]
    fn physical_keys_get_codes_that_tell_them_apart_and_stay_put() {
        let a = PhysicalKey::Code(WinitKeyCode::KeyA);
        let b = PhysicalKey::Code(WinitKeyCode::KeyB);
        assert_ne!(key_code(a), key_code(b));
        assert_eq!(key_code(a), key_code(a));
    }

    #[test]
    fn a_key_without_a_scancode_still_gets_a_code_of_its_own() {
        let unidentified = PhysicalKey::Unidentified(NativeKeyCode::Unidentified);
        let macos = PhysicalKey::Unidentified(NativeKeyCode::MacOS(0x7fff));
        assert_eq!(key_code(unidentified), key_code(unidentified));
        assert_ne!(key_code(unidentified), key_code(macos));
    }
}
