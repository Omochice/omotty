//! Turns winit's view of a key going down or up into the toolkit-free values the app routes.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use omotty_core::domain::key_input::{Key, KeyInput};
use omotty_core::domain::key_stroke::{Code, KeyCode, KeyStroke};
use winit::event::KeyEvent;
use winit::keyboard::{
    Key as WinitKey, KeyCode as WinitKeyCode, ModifiersState, NamedKey, PhysicalKey,
};
use winit::platform::scancode::PhysicalKeyExtScancode as _;

use crate::input::chord::modifiers;

/// The stroke `event` reports, down or up, with the modifiers in `state`.
pub fn key_stroke(event: &KeyEvent, state: ModifiersState) -> KeyStroke {
    KeyStroke {
        input: key_input(&event.logical_key, event.text.as_deref(), state),
        code: key_code(event.physical_key),
        position: key_position(event.physical_key),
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

/// Matches `code` against the winit key codes named as their DOM codes are, then against the pairs named apart.
macro_rules! dom_code {
    ($code:expr; $($same:ident),* $(,)?; $($winit:ident => $dom:ident),* $(,)?) => {
        match $code {
            $(WinitKeyCode::$same => Code::$same,)*
            $(WinitKeyCode::$winit => Code::$dom,)*
            _ => Code::Unidentified,
        }
    };
}

/// Where `key` is on the keyboard, as the W3C UI Events `code` names it, or [`Code::Unidentified`] for a key with no such name.
fn key_position(key: PhysicalKey) -> Code {
    let PhysicalKey::Code(code) = key else {
        return Code::Unidentified;
    };
    // winit's Meta, Hyper and Turbo stay unidentified rather than mapped.
    // keyboard-types deprecates its codes for these legacy keys, and winit documents that its Meta is not the specification's Super.
    dom_code!(code;
        Backquote, Backslash, BracketLeft, BracketRight, Comma, Digit0, Digit1, Digit2, Digit3,
        Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Equal, IntlBackslash, IntlRo, IntlYen,
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ, Minus, Period, Quote,
        Semicolon, Slash, AltLeft, AltRight, Backspace, CapsLock, ContextMenu, ControlLeft,
        ControlRight, Enter, ShiftLeft, ShiftRight, Space, Tab, Convert, KanaMode, Lang1, Lang2,
        Lang3, Lang4, Lang5, NonConvert, Delete, End, Help, Home, Insert, PageDown, PageUp,
        ArrowDown, ArrowLeft, ArrowRight, ArrowUp, NumLock, Numpad0, Numpad1, Numpad2, Numpad3,
        Numpad4, Numpad5, Numpad6, Numpad7, Numpad8, Numpad9, NumpadAdd, NumpadBackspace,
        NumpadClear, NumpadClearEntry, NumpadComma, NumpadDecimal, NumpadDivide, NumpadEnter,
        NumpadEqual, NumpadHash, NumpadMemoryAdd, NumpadMemoryClear, NumpadMemoryRecall,
        NumpadMemoryStore, NumpadMemorySubtract, NumpadMultiply, NumpadParenLeft,
        NumpadParenRight, NumpadStar, NumpadSubtract, Escape, Fn, FnLock, PrintScreen,
        ScrollLock, Pause, BrowserBack, BrowserFavorites, BrowserForward, BrowserHome,
        BrowserRefresh, BrowserSearch, BrowserStop, Eject, LaunchApp1, LaunchApp2, LaunchMail,
        MediaPlayPause, MediaSelect, MediaStop, MediaTrackNext, MediaTrackPrevious, Power, Sleep,
        AudioVolumeDown, AudioVolumeMute, AudioVolumeUp, WakeUp, Abort, Resume, Suspend, Again,
        Copy, Cut, Find, Open, Paste, Props, Select, Undo, Hiragana, Katakana, F1, F2, F3, F4, F5,
        F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24,
        F25, F26, F27, F28, F29, F30, F31, F32, F33, F34, F35;
        SuperLeft => MetaLeft,
        SuperRight => MetaRight,
    )
}

/// The key `key` is to the app's rules.
pub(super) fn pty_key(key: &WinitKey) -> Key {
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
        WinitKey::Named(NamedKey::Insert) => Key::Insert,
        WinitKey::Named(NamedKey::Shift) => Key::Shift,
        WinitKey::Named(NamedKey::Control) => Key::Control,
        WinitKey::Named(NamedKey::Alt) => Key::Alt,
        WinitKey::Named(NamedKey::Super) => Key::Meta,
        WinitKey::Character(text) => Key::Character(text.to_string()),
        WinitKey::Named(named) => function_key(*named).map_or(Key::Other, Key::F),
        _ => Key::Other,
    }
}

/// The number of the function key `key` is, if it is one.
fn function_key(key: NamedKey) -> Option<u8> {
    use NamedKey::*;
    // winit names the keys one by one, with nothing to compute the number from.
    const KEYS: [NamedKey; 35] = [
        F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20,
        F21, F22, F23, F24, F25, F26, F27, F28, F29, F30, F31, F32, F33, F34, F35,
    ];
    let index = KEYS.iter().position(|&named| named == key)?;
    u8::try_from(index + 1).ok()
}

#[cfg(test)]
mod tests {
    use omotty_core::domain::strip_keys::Modifiers;
    use winit::keyboard::NativeKeyCode;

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
    fn navigation_function_and_modifier_keys_are_named() {
        let cases = [
            (NamedKey::Home, Key::Home),
            (NamedKey::End, Key::End),
            (NamedKey::PageUp, Key::PageUp),
            (NamedKey::PageDown, Key::PageDown),
            (NamedKey::Delete, Key::Delete),
            (NamedKey::Insert, Key::Insert),
            (NamedKey::F1, Key::F(1)),
            (NamedKey::F35, Key::F(35)),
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
            &WinitKey::Named(NamedKey::MediaPlayPause),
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

    #[test]
    fn a_key_is_placed_by_its_position_on_the_keyboard() {
        let cases = [
            (WinitKeyCode::KeyA, Code::KeyA),
            (WinitKeyCode::Digit1, Code::Digit1),
            (WinitKeyCode::Space, Code::Space),
            (WinitKeyCode::ArrowLeft, Code::ArrowLeft),
            (WinitKeyCode::SuperLeft, Code::MetaLeft),
        ];
        for (winit, expected) in cases {
            assert_eq!(
                key_position(PhysicalKey::Code(winit)),
                expected,
                "{winit:?}"
            );
        }
    }

    #[test]
    fn a_key_without_a_dom_code_is_unidentified() {
        let unnamed = PhysicalKey::Unidentified(NativeKeyCode::MacOS(0x7fff));
        assert_eq!(key_position(unnamed), Code::Unidentified);
        assert_eq!(
            key_position(PhysicalKey::Code(WinitKeyCode::Meta)),
            Code::Unidentified
        );
    }
}
