//! Turns the app's view of a key going down or up into the DOM event a page receives.

use keyboard_types::{Key as DomKey, KeyState, KeyboardEvent, Modifiers as DomModifiers, NamedKey};
use omotty_core::domain::key_input::{Key, KeyInput};
use omotty_core::domain::key_stroke::KeyStroke;
use omotty_core::domain::strip_keys::Modifiers;

/// The DOM event `stroke` stands for.
pub fn keyboard_event(stroke: &KeyStroke) -> KeyboardEvent {
    KeyboardEvent {
        state: if stroke.pressed {
            KeyState::Down
        } else {
            KeyState::Up
        },
        key: dom_key(&stroke.input),
        code: stroke.position,
        modifiers: dom_modifiers(stroke.input.modifiers),
        repeat: stroke.repeat,
        ..KeyboardEvent::default()
    }
}

/// The DOM key of `input`.
///
/// The space bar types a character in the DOM, and a key the app does not name is still the text it typed, so that a page's text fields take every character.
fn dom_key(input: &KeyInput) -> DomKey {
    let named = match &input.key {
        Key::Character(text) => return DomKey::Character(text.clone()),
        Key::Space => return DomKey::Character(" ".to_owned()),
        Key::Enter => NamedKey::Enter,
        Key::Backspace => NamedKey::Backspace,
        Key::Tab => NamedKey::Tab,
        Key::Escape => NamedKey::Escape,
        Key::ArrowUp => NamedKey::ArrowUp,
        Key::ArrowDown => NamedKey::ArrowDown,
        Key::ArrowLeft => NamedKey::ArrowLeft,
        Key::ArrowRight => NamedKey::ArrowRight,
        Key::Home => NamedKey::Home,
        Key::End => NamedKey::End,
        Key::PageUp => NamedKey::PageUp,
        Key::PageDown => NamedKey::PageDown,
        Key::Delete => NamedKey::Delete,
        Key::Insert => NamedKey::Insert,
        Key::F(number) => function_key(*number),
        Key::Shift => NamedKey::Shift,
        Key::Control => NamedKey::Control,
        Key::Alt => NamedKey::Alt,
        Key::Meta => NamedKey::Meta,
        Key::Other => match &input.text {
            Some(text) => return DomKey::Character(text.clone()),
            None => NamedKey::Unidentified,
        },
    };
    DomKey::Named(named)
}

/// The DOM key of the function key `number`, or an unidentified one for a number no keyboard has.
fn function_key(number: u8) -> NamedKey {
    use NamedKey::*;
    const KEYS: [NamedKey; 35] = [
        F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20,
        F21, F22, F23, F24, F25, F26, F27, F28, F29, F30, F31, F32, F33, F34, F35,
    ];
    usize::from(number)
        .checked_sub(1)
        .and_then(|index| KEYS.get(index).copied())
        .unwrap_or(Unidentified)
}

fn dom_modifiers(modifiers: Modifiers) -> DomModifiers {
    let mut dom = DomModifiers::empty();
    dom.set(DomModifiers::CONTROL, modifiers.control);
    dom.set(DomModifiers::ALT, modifiers.alt);
    dom.set(DomModifiers::SHIFT, modifiers.shift);
    dom.set(DomModifiers::META, modifiers.platform);
    dom
}

#[cfg(test)]
mod tests {
    use omotty_core::domain::key_stroke::{Code, KeyCode};

    use super::*;

    fn stroke(key: Key, text: Option<&str>, modifiers: Modifiers, pressed: bool) -> KeyStroke {
        KeyStroke {
            input: KeyInput {
                key,
                text: text.map(str::to_owned),
                modifiers,
            },
            code: KeyCode(1),
            position: Code::Unidentified,
            pressed,
            repeat: false,
        }
    }

    #[test]
    fn a_character_goes_down_as_itself() {
        let event = keyboard_event(&stroke(
            Key::Character("j".to_owned()),
            Some("j"),
            Modifiers::default(),
            true,
        ));
        assert_eq!(event.key, DomKey::Character("j".to_owned()));
        assert_eq!(event.state, KeyState::Down);
        assert!(event.modifiers.is_empty());
    }

    #[test]
    fn the_key_keeps_its_position_whatever_it_types() {
        let event = keyboard_event(&KeyStroke {
            position: Code::KeyQ,
            ..stroke(
                Key::Character("a".to_owned()),
                Some("a"),
                Modifiers::default(),
                true,
            )
        });
        assert_eq!(event.code, Code::KeyQ);
    }

    #[test]
    fn a_release_goes_up() {
        let event = keyboard_event(&stroke(Key::Escape, None, Modifiers::default(), false));
        assert_eq!(event.key, DomKey::Named(NamedKey::Escape));
        assert_eq!(event.state, KeyState::Up);
    }

    #[test]
    fn the_space_bar_types_a_space() {
        let event = keyboard_event(&stroke(Key::Space, Some(" "), Modifiers::default(), true));
        assert_eq!(event.key, DomKey::Character(" ".to_owned()));
    }

    #[test]
    fn a_function_key_is_named_by_its_number() {
        let cases = [
            (1, NamedKey::F1),
            (12, NamedKey::F12),
            (35, NamedKey::F35),
            (0, NamedKey::Unidentified),
            (36, NamedKey::Unidentified),
        ];
        for (number, expected) in cases {
            let event = keyboard_event(&stroke(Key::F(number), None, Modifiers::default(), true));
            assert_eq!(event.key, DomKey::Named(expected), "{number}");
        }
    }

    #[test]
    fn an_unnamed_key_is_the_text_it_typed_or_unidentified() {
        let typed = keyboard_event(&stroke(Key::Other, Some("§"), Modifiers::default(), true));
        assert_eq!(typed.key, DomKey::Character("§".to_owned()));
        let silent = keyboard_event(&stroke(Key::Other, None, Modifiers::default(), true));
        assert_eq!(silent.key, DomKey::Named(NamedKey::Unidentified));
    }

    #[test]
    fn the_platform_key_is_meta_and_fn_has_no_dom_name() {
        let modifiers = Modifiers {
            control: true,
            alt: false,
            shift: true,
            platform: true,
            function: true,
        };
        let event = keyboard_event(&stroke(
            Key::Character("a".to_owned()),
            None,
            modifiers,
            true,
        ));
        assert_eq!(
            event.modifiers,
            DomModifiers::CONTROL | DomModifiers::SHIFT | DomModifiers::META
        );
    }
}
