//! Turns the app's view of a key press into the key event the daemon encodes for a session's PTY.

use felis_protocol::messages::{FKey, Key as WireKey, KeyEvent, KeyEventKind, KeyLocation};
use felis_protocol::messages::{KeyMods, NamedKey};
use omotty_core::domain::key_input::{Key, reaches_program};
use omotty_core::domain::key_stroke::{Code, KeyStroke};
use omotty_core::domain::strip_keys::Modifiers;

/// What Alt does to a key that types a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltKey {
    /// It is reported to the program, which reads Alt+B as `ESC b`.
    Modifies,
    /// It has already picked the character, as Option does on macOS, and is not reported with it.
    /// Beside Control it picks none, and is reported.
    Composes,
}

/// The key event `stroke` stands for, or `None` for a press no program is to hear of.
pub(crate) fn key_event(stroke: &KeyStroke, alt: AltKey) -> Option<KeyEvent> {
    let input = &stroke.input;
    if !reaches_program(input) {
        return None;
    }
    let key = wire_key(&input.key);
    let mut mods = key_mods(input.modifiers);
    let picked = alt == AltKey::Composes && !input.modifiers.control;
    if picked && matches!(key, WireKey::Character(_)) {
        mods.remove(KeyMods::ALT);
    }
    Some(KeyEvent {
        key,
        text: input.text.clone(),
        mods,
        kind: if stroke.repeat {
            KeyEventKind::Repeat
        } else {
            KeyEventKind::Press
        },
        location: location(stroke.position),
    })
}

fn wire_key(key: &Key) -> WireKey {
    let named = match key {
        Key::Character(text) => return WireKey::Character(text.clone()),
        Key::Enter => NamedKey::Enter,
        Key::Backspace => NamedKey::Backspace,
        Key::Tab => NamedKey::Tab,
        Key::Escape => NamedKey::Escape,
        Key::Space => NamedKey::Space,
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
        Key::F(number) => match FKey::new(*number) {
            Some(number) => NamedKey::F(number),
            None => return WireKey::Other,
        },
        Key::Shift | Key::Control | Key::Alt | Key::Meta | Key::Other => return WireKey::Other,
    };
    WireKey::Named(named)
}

fn key_mods(modifiers: Modifiers) -> KeyMods {
    let mut mods = KeyMods::empty();
    mods.set(KeyMods::CTRL, modifiers.control);
    mods.set(KeyMods::SHIFT, modifiers.shift);
    mods.set(KeyMods::ALT, modifiers.alt);
    mods
}

/// The part of the keyboard `position` is in, as far as an encoding depends on it.
// Left and right are left out, as only the modifier keys come in such pairs and those are not sent.
fn location(position: Code) -> KeyLocation {
    match position {
        Code::Numpad0
        | Code::Numpad1
        | Code::Numpad2
        | Code::Numpad3
        | Code::Numpad4
        | Code::Numpad5
        | Code::Numpad6
        | Code::Numpad7
        | Code::Numpad8
        | Code::Numpad9
        | Code::NumpadAdd
        | Code::NumpadComma
        | Code::NumpadDecimal
        | Code::NumpadDivide
        | Code::NumpadEnter
        | Code::NumpadEqual
        | Code::NumpadMultiply
        | Code::NumpadSubtract => KeyLocation::Numpad,
        _ => KeyLocation::Standard,
    }
}

#[cfg(test)]
mod tests {
    use omotty_core::domain::key_input::KeyInput;
    use omotty_core::domain::key_stroke::KeyCode;

    use super::*;

    const ALT: Modifiers = Modifiers {
        control: false,
        alt: true,
        shift: false,
        platform: false,
        function: false,
    };

    fn stroke(key: Key, text: Option<&str>, modifiers: Modifiers) -> KeyStroke {
        KeyStroke {
            input: KeyInput {
                key,
                text: text.map(str::to_owned),
                modifiers,
            },
            code: KeyCode(1),
            position: Code::Unidentified,
            pressed: true,
            repeat: false,
        }
    }

    fn character(text: &str, modifiers: Modifiers) -> KeyStroke {
        stroke(Key::Character(text.to_owned()), Some(text), modifiers)
    }

    #[test]
    fn a_named_key_keeps_its_name_and_its_modifiers() {
        let shift_tab = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let event = key_event(&stroke(Key::Tab, Some("\t"), shift_tab), AltKey::Modifies);
        assert_eq!(
            event,
            Some(KeyEvent {
                key: WireKey::Named(NamedKey::Tab),
                text: Some("\t".to_owned()),
                mods: KeyMods::SHIFT,
                kind: KeyEventKind::Press,
                location: KeyLocation::Standard,
            })
        );
    }

    #[test]
    fn a_function_key_keeps_its_number() {
        let event = key_event(
            &stroke(Key::F(5), None, Modifiers::default()),
            AltKey::Modifies,
        );
        assert_eq!(
            event.map(|event| event.key),
            Some(WireKey::Named(NamedKey::F(FKey::lit(5))))
        );
    }

    #[test]
    fn alt_is_reported_with_a_character_only_when_it_did_not_pick_it() {
        let mods = |event: Option<KeyEvent>| event.map(|event| event.mods);
        assert_eq!(
            mods(key_event(&character("b", ALT), AltKey::Modifies)),
            Some(KeyMods::ALT)
        );
        assert_eq!(
            mods(key_event(&character("∫", ALT), AltKey::Composes)),
            Some(KeyMods::empty())
        );
    }

    #[test]
    fn alt_is_reported_with_a_named_key_even_where_it_picks_characters() {
        let event = key_event(&stroke(Key::ArrowLeft, None, ALT), AltKey::Composes);
        assert_eq!(event.map(|event| event.mods), Some(KeyMods::ALT));
    }

    #[test]
    fn alt_is_reported_beside_control_which_keeps_it_from_picking_characters() {
        let control_alt = Modifiers {
            control: true,
            ..ALT
        };
        let event = key_event(&character("b", control_alt), AltKey::Composes);
        let mods = event.map(|event| event.mods);
        assert_eq!(mods, Some(KeyMods::CTRL | KeyMods::ALT));
    }

    #[test]
    fn a_held_key_is_a_repeat() {
        let held = KeyStroke {
            repeat: true,
            ..character("a", Modifiers::default())
        };
        let event = key_event(&held, AltKey::Modifies);
        assert_eq!(event.map(|event| event.kind), Some(KeyEventKind::Repeat));
    }

    #[test]
    fn a_key_of_the_number_pad_is_told_apart_by_where_it_is() {
        let on_the_pad = KeyStroke {
            position: Code::NumpadEnter,
            ..stroke(Key::Enter, Some("\r"), Modifiers::default())
        };
        let event = key_event(&on_the_pad, AltKey::Modifies);
        assert_eq!(event.map(|event| event.location), Some(KeyLocation::Numpad));
    }

    #[test]
    fn a_press_no_program_is_to_hear_of_is_no_event() {
        assert_eq!(
            key_event(&stroke(Key::Alt, None, ALT), AltKey::Modifies),
            None
        );
    }
}
