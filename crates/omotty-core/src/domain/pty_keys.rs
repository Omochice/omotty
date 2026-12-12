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
