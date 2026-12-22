//! What a key press types, and whether the program in a terminal is to hear of it.

use crate::domain::strip_keys::Modifiers;

/// A key, as far as a terminal or a page tells keys apart.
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

/// Whether the program in a terminal is to hear of `input`.
///
/// The press of a modifier key alone says nothing yet, a key that neither has a name nor types anything has nothing to say, and what is pressed with the platform modifier is meant for omotty.
pub fn reaches_program(input: &KeyInput) -> bool {
    if input.modifiers.platform {
        return false;
    }
    match input.key {
        Key::Shift | Key::Control | Key::Alt | Key::Meta => false,
        Key::Other => input.text.is_some(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn a_modifier_pressed_alone_is_kept_from_the_program() {
        for key in [Key::Shift, Key::Control, Key::Alt, Key::Meta] {
            assert!(!reaches_program(&plain(key.clone())), "{key:?}");
        }
    }

    #[test]
    fn characters_and_named_keys_reach_the_program() {
        let keys = [
            Key::Character("a".to_owned()),
            Key::Enter,
            Key::ArrowUp,
            Key::PageUp,
            Key::F(1),
        ];
        for key in keys {
            assert!(reaches_program(&plain(key.clone())), "{key:?}");
        }
    }

    #[test]
    fn a_key_without_a_name_reaches_the_program_only_with_the_text_it_types() {
        let typed = press(Key::Other, Some("§"), Modifiers::default());
        assert!(reaches_program(&typed));
        assert!(!reaches_program(&plain(Key::Other)));
    }

    #[test]
    fn nothing_pressed_with_the_platform_modifier_reaches_the_program() {
        assert!(!reaches_program(&press(Key::Enter, None, PLATFORM)));
        let v = Key::Character("v".to_owned());
        assert!(!reaches_program(&press(v, Some("v"), PLATFORM)));
    }
}
