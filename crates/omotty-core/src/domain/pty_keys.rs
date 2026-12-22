//! The bytes a key press writes into a terminal's PTY.

use crate::domain::strip_keys::Modifiers;

/// A key as the PTY encoding tells keys apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    /// Enter or Return.
    Enter,
    /// Backspace, which is Delete on macOS.
    Backspace,
    /// Tab.
    Tab,
    /// Escape.
    Escape,
    /// The up arrow.
    ArrowUp,
    /// The down arrow.
    ArrowDown,
    /// The right arrow.
    ArrowRight,
    /// The left arrow.
    ArrowLeft,
    /// The space bar.
    Space,
    /// Home.
    Home,
    /// End.
    End,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// Forward Delete, which is Fn-Delete on macOS.
    Delete,
    /// Insert, which Mac keyboards leave out.
    Insert,
    /// The function key of this number, counted from 1.
    F(u8),
    /// The Shift key itself.
    Shift,
    /// The Control key itself.
    Control,
    /// The Alt key itself, which is Option on macOS.
    Alt,
    /// The platform key itself, which is Command on macOS.
    Meta,
    /// A key standing for this text under the keyboard layout and modifiers.
    Character(String),
    /// Any other key.
    Other,
}

/// A key press as the focused terminal receives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInput {
    /// The key as the keyboard layout and the modifiers produced it.
    pub key: Key,
    /// The text the press produces, if any.
    pub text: Option<String>,
    /// The modifier keys held down.
    pub modifiers: Modifiers,
}

/// The bytes `input` writes into the PTY, or `None` for a press that writes nothing.
///
/// `application_cursor` tells whether the terminal asked for application cursor keys, which changes what the arrows send.
/// A press with the platform modifier held writes nothing.
pub fn key_bytes(input: &KeyInput, application_cursor: bool) -> Option<Vec<u8>> {
    if input.modifiers.platform {
        return None;
    }
    let arrow = |letter: u8| {
        let lead = if application_cursor { b'O' } else { b'[' };
        vec![0x1b, lead, letter]
    };
    match &input.key {
        Key::Enter => Some(b"\r".to_vec()),
        Key::Backspace => Some(vec![0x7f]),
        Key::Tab => Some(b"\t".to_vec()),
        Key::Escape => Some(vec![0x1b]),
        Key::ArrowUp => Some(arrow(b'A')),
        Key::ArrowDown => Some(arrow(b'B')),
        Key::ArrowRight => Some(arrow(b'C')),
        Key::ArrowLeft => Some(arrow(b'D')),
        Key::Space => Some(b" ".to_vec()),
        Key::Character(text) if input.modifiers.control => {
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphabetic() => {
                    Some(vec![c.to_ascii_lowercase() as u8 - b'a' + 1])
                }
                _ => None,
            }
        }
        _ => input.text.as_ref().map(|text| text.as_bytes().to_vec()),
    }
}

/// Whether `input` writes anything into the PTY, which the press of a modifier key alone does not.
pub fn writes_to_pty(input: &KeyInput) -> bool {
    // The cursor keys a terminal asked for change the bytes of an arrow, not whether it sends any.
    key_bytes(input, false).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_modifier_pressed_alone_writes_nothing() {
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        assert!(!writes_to_pty(&press(Key::Alt, None, alt)));
        assert!(writes_to_pty(&plain(Key::ArrowUp)));
        assert!(writes_to_pty(&press(
            Key::Character("a".to_owned()),
            Some("a"),
            Modifiers::default()
        )));
    }

    const CONTROL: Modifiers = Modifiers {
        control: true,
        alt: false,
        shift: false,
        platform: false,
        function: false,
    };

    const PLATFORM: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: false,
        platform: true,
        function: false,
    };

    fn press(key: Key, text: Option<&str>, modifiers: Modifiers) -> KeyInput {
        KeyInput {
            key,
            text: text.map(str::to_owned),
            modifiers,
        }
    }

    fn plain(key: Key) -> KeyInput {
        press(key, None, Modifiers::default())
    }

    fn typed(text: &str) -> KeyInput {
        press(
            Key::Character(text.to_owned()),
            Some(text),
            Modifiers::default(),
        )
    }

    #[test]
    fn editing_keys_send_their_control_characters() {
        assert_eq!(key_bytes(&plain(Key::Enter), false), Some(b"\r".to_vec()));
        assert_eq!(key_bytes(&plain(Key::Backspace), false), Some(vec![0x7f]));
        assert_eq!(key_bytes(&plain(Key::Tab), false), Some(b"\t".to_vec()));
        assert_eq!(key_bytes(&plain(Key::Escape), false), Some(vec![0x1b]));
        assert_eq!(key_bytes(&plain(Key::Space), false), Some(b" ".to_vec()));
    }

    #[test]
    fn arrows_send_csi_sequences_in_normal_cursor_mode() {
        assert_eq!(
            key_bytes(&plain(Key::ArrowUp), false),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            key_bytes(&plain(Key::ArrowDown), false),
            Some(b"\x1b[B".to_vec())
        );
        assert_eq!(
            key_bytes(&plain(Key::ArrowRight), false),
            Some(b"\x1b[C".to_vec())
        );
        assert_eq!(
            key_bytes(&plain(Key::ArrowLeft), false),
            Some(b"\x1b[D".to_vec())
        );
    }

    #[test]
    fn arrows_send_ss3_sequences_in_application_cursor_mode() {
        assert_eq!(
            key_bytes(&plain(Key::ArrowUp), true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            key_bytes(&plain(Key::ArrowLeft), true),
            Some(b"\x1bOD".to_vec())
        );
    }

    #[test]
    fn a_character_sends_the_text_it_produces() {
        assert_eq!(key_bytes(&typed("a"), false), Some(b"a".to_vec()));
        assert_eq!(
            key_bytes(&typed("ち"), false),
            Some("ち".as_bytes().to_vec())
        );
    }

    #[test]
    fn control_with_a_letter_sends_its_control_code_whatever_the_case() {
        let ctrl_c = press(Key::Character("c".to_owned()), Some("c"), CONTROL);
        let ctrl_shift_c = press(Key::Character("C".to_owned()), Some("C"), CONTROL);
        assert_eq!(key_bytes(&ctrl_c, false), Some(vec![0x03]));
        assert_eq!(key_bytes(&ctrl_shift_c, false), Some(vec![0x03]));
    }

    #[test]
    fn control_with_anything_but_a_single_letter_sends_nothing_rather_than_its_text() {
        let ctrl_digit = press(Key::Character("1".to_owned()), Some("1"), CONTROL);
        let ctrl_two_chars = press(Key::Character("ab".to_owned()), Some("ab"), CONTROL);
        assert_eq!(key_bytes(&ctrl_digit, false), None);
        assert_eq!(key_bytes(&ctrl_two_chars, false), None);
    }

    #[test]
    fn control_leaves_the_editing_keys_alone() {
        assert_eq!(
            key_bytes(&press(Key::Enter, None, CONTROL), false),
            Some(b"\r".to_vec())
        );
    }

    #[test]
    fn any_other_key_sends_its_text_or_nothing() {
        assert_eq!(
            key_bytes(&press(Key::Other, Some("é"), Modifiers::default()), false),
            Some("é".as_bytes().to_vec())
        );
        assert_eq!(key_bytes(&plain(Key::Other), false), None);
    }

    #[test]
    fn keys_the_encoding_has_no_sequence_for_send_what_any_other_key_sends() {
        let keys = [
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::Delete,
            Key::Shift,
            Key::Control,
            Key::Alt,
            Key::Meta,
        ];
        for key in keys {
            assert_eq!(
                key_bytes(&plain(key.clone()), false),
                key_bytes(&plain(Key::Other), false),
                "{key:?}"
            );
            assert_eq!(
                key_bytes(&press(key.clone(), Some("x"), CONTROL), false),
                key_bytes(&press(Key::Other, Some("x"), CONTROL), false),
                "{key:?}"
            );
        }
    }

    #[test]
    fn nothing_pressed_with_the_platform_modifier_reaches_the_pty() {
        assert_eq!(key_bytes(&press(Key::Enter, None, PLATFORM), false), None);
        assert_eq!(
            key_bytes(
                &press(Key::Character("v".to_owned()), Some("v"), PLATFORM),
                false
            ),
            None
        );
    }
}
