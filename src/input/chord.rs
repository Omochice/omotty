//! Turns winit's view of a key press into the toolkit-free chord the strip rules match on.

use omotty_core::domain::strip_keys::{Chord, Modifiers};
use winit::keyboard::{Key, ModifiersState};

use crate::input::key_input::pty_key;

/// The chord `key` makes with the modifiers in `state`, or `None` for a key no chord names.
///
/// `key` should be the key without modifiers, because macOS turns Option combinations into other characters.
pub fn chord(key: &Key, state: ModifiersState) -> Option<Chord<'_>> {
    Some(Chord::new(modifiers(state), key_name(key)?))
}

/// The text a key types with Shift alone, going by the `logical` key it is with the modifiers in `state`.
///
/// `alt_composes` says whether Alt picks other characters, as Option does on macOS unless a window takes it for Alt.
/// Returns `None` when Shift is not held or the text cannot be told.
pub fn shifted(logical: &Key, state: ModifiersState, alt_composes: bool) -> Option<&str> {
    // winit leaves Alt out of the logical key once Control or Command is held.
    let composed = alt_composes && state.alt_key() && !state.control_key() && !state.super_key();
    match logical {
        Key::Character(text) if state.shift_key() && !composed => Some(text),
        _ => None,
    }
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
        key => pty_key(key).name(),
    }
}

#[cfg(test)]
mod tests {
    use winit::keyboard::NamedKey;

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
            Some(Chord::new(
                Modifiers {
                    control: true,
                    alt: true,
                    ..Modifiers::default()
                },
                "h"
            ))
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
    fn what_a_key_types_with_shift_is_known_unless_alt_changes_it() {
        const SHIFT: ModifiersState = ModifiersState::SHIFT;
        const ALT: ModifiersState = ModifiersState::ALT;
        let key = character("?");
        for (state, alt_composes, known) in [
            (SHIFT, true, true),
            (SHIFT | ModifiersState::SUPER, true, true),
            (SHIFT | ModifiersState::CONTROL | ALT, true, true),
            (SHIFT | ALT, false, true),
            (SHIFT | ALT, true, false),
            (ALT, false, false),
        ] {
            assert_eq!(
                shifted(&key, state, alt_composes),
                known.then_some("?"),
                "{state:?}, {alt_composes}"
            );
        }
        assert_eq!(shifted(&Key::Named(NamedKey::Enter), SHIFT, false), None);
    }

    #[test]
    fn a_key_that_types_no_text_goes_by_its_name() {
        for (named, name) in [
            (NamedKey::Enter, "enter"),
            (NamedKey::ArrowUp, "up"),
            (NamedKey::Space, "space"),
            (NamedKey::F5, "f5"),
        ] {
            let key = Key::Named(named);
            assert_eq!(
                chord(&key, ModifiersState::empty()).map(|chord| chord.key),
                Some(name)
            );
        }
    }

    #[test]
    fn a_key_no_chord_names_makes_no_chord() {
        let key = Key::Named(NamedKey::Shift);
        assert_eq!(chord(&key, ModifiersState::SHIFT), None);
    }
}
