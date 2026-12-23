//! Turns winit's view of a key press into the toolkit-free chord the strip rules match on.

use omotty_core::domain::strip_keys::{Chord, Modifiers};
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// The chord `key` makes with the modifiers in `state`, or `None` for a key no chord names.
///
/// `key` should be the key without modifiers, because macOS turns Option combinations into other characters.
pub fn chord(key: &Key, state: ModifiersState) -> Option<Chord<'_>> {
    Some(Chord {
        modifiers: modifiers(state),
        key: key_name(key)?,
    })
}

/// The modifiers held down in `state`.
pub fn modifiers(state: ModifiersState) -> Modifiers {
    Modifiers {
        control: state.control_key(),
        alt: state.alt_key(),
        shift: state.shift_key(),
        platform: state.super_key(),
        // winit does not report Fn, so no chord can ask for it.
        function: false,
    }
}

fn key_name(key: &Key) -> Option<&str> {
    match key {
        Key::Character(text) => Some(text.as_str()),
        Key::Named(named) => named_key(*named),
        _ => None,
    }
}

fn named_key(key: NamedKey) -> Option<&'static str> {
    Some(match key {
        NamedKey::Enter => "enter",
        NamedKey::Tab => "tab",
        NamedKey::Space => "space",
        NamedKey::Escape => "escape",
        NamedKey::Backspace => "backspace",
        NamedKey::Delete => "delete",
        NamedKey::Insert => "insert",
        NamedKey::ArrowUp => "up",
        NamedKey::ArrowDown => "down",
        NamedKey::ArrowLeft => "left",
        NamedKey::ArrowRight => "right",
        NamedKey::Home => "home",
        NamedKey::End => "end",
        NamedKey::PageUp => "pageup",
        NamedKey::PageDown => "pagedown",
        NamedKey::F1 => "f1",
        NamedKey::F2 => "f2",
        NamedKey::F3 => "f3",
        NamedKey::F4 => "f4",
        NamedKey::F5 => "f5",
        NamedKey::F6 => "f6",
        NamedKey::F7 => "f7",
        NamedKey::F8 => "f8",
        NamedKey::F9 => "f9",
        NamedKey::F10 => "f10",
        NamedKey::F11 => "f11",
        NamedKey::F12 => "f12",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn character(text: &str) -> Key {
        Key::Character(text.into())
    }

    #[test]
    fn control_and_alt_are_kept_and_command_is_the_platform_modifier() {
        let key = character("h");
        let made = chord(&key, ModifiersState::CONTROL | ModifiersState::ALT);
        assert_eq!(
            made,
            Some(Chord {
                modifiers: Modifiers {
                    control: true,
                    alt: true,
                    ..Modifiers::default()
                },
                key: "h",
            })
        );
        let key = character("t");
        let made = chord(&key, ModifiersState::SUPER | ModifiersState::SHIFT);
        assert_eq!(
            made.map(|made| made.modifiers),
            Some(Modifiers {
                shift: true,
                platform: true,
                ..Modifiers::default()
            })
        );
    }

    #[test]
    fn a_key_without_a_character_is_named_by_a_word() {
        for (key, name) in [
            (NamedKey::Enter, "enter"),
            (NamedKey::ArrowUp, "up"),
            (NamedKey::PageDown, "pagedown"),
            (NamedKey::F12, "f12"),
        ] {
            assert_eq!(
                chord(&Key::Named(key), ModifiersState::empty()).map(|chord| chord.key),
                Some(name)
            );
        }
    }

    #[test]
    fn a_key_no_chord_names_makes_no_chord() {
        let key = Key::Named(NamedKey::Shift);
        assert_eq!(chord(&key, ModifiersState::CONTROL), None);
    }
}
