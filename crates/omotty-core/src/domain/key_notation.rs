//! How the user writes a key and the modifiers held with it, such as `alt+shift+h`.
//!
//! The notation is that of the felis keymap, with `cmd` as another word for its `super`.

use std::fmt;

use crate::domain::key_input::key_name;
use crate::domain::strip_keys::{Chord, Modifiers};

/// Why something the user wrote names no key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadKeys {
    /// There is no such modifier.
    Modifier(String),
    /// There is no such key.
    Key(String),
    /// Shift was named beside a key that goes by the text it types.
    Shift,
    /// The key always leaves copy mode or the field of a page.
    Escape,
}

impl fmt::Display for BadKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Modifier(name) => write!(
                f,
                "there is no modifier \"{name}\", only ctrl, alt, shift and cmd"
            ),
            Self::Key(name) => write!(f, "there is no key \"{name}\""),
            Self::Shift => f.write_str("shift goes without saying here, as in \"V\" or \"$\""),
            Self::Escape => f.write_str("escape always leaves copy mode or the field of a page"),
        }
    }
}

/// A chord read from what the user wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenChord {
    modifiers: Modifiers,
    key: String,
}

impl WrittenChord {
    /// Reads a chord whose key goes by what it types without modifiers.
    ///
    /// A capital letter stands for the letter with Shift.
    /// A symbol stands for itself, as the keyboard decides which of them take Shift.
    ///
    /// # Errors
    /// Fails when `text` names an unknown modifier or key.
    pub fn pressed(text: &str) -> Result<Self, BadKeys> {
        let mut chord = Self::read(text)?;
        if chord.key.chars().all(char::is_uppercase) {
            chord.modifiers.shift = true;
            // The first character alone, as Unicode has `İ` become an `i` with a dot over it, while the key that types it is that of a plain `i`.
            chord.key = chord
                .key
                .chars()
                .filter_map(|capital| capital.to_lowercase().next())
                .collect();
        }
        Ok(chord)
    }

    /// Reads a chord whose key goes by the text it types with Shift already applied, as the keys of copy mode do.
    ///
    /// # Errors
    /// Fails when `text` names an unknown modifier or key, Shift, or Escape.
    pub fn typed(text: &str) -> Result<Self, BadKeys> {
        let chord = Self::read(text)?;
        if chord.modifiers.shift {
            return Err(BadKeys::Shift);
        }
        if chord.key == "escape" {
            return Err(BadKeys::Escape);
        }
        Ok(chord)
    }

    fn read(text: &str) -> Result<Self, BadKeys> {
        let mut modifiers = Modifiers::default();
        let mut key = text;
        // A plus sign with nothing before or after it is the key itself, as in `cmd++`.
        while let Some((name, rest)) = key.split_once('+')
            && !name.is_empty()
            && !rest.is_empty()
        {
            *modifier(&mut modifiers, name).ok_or_else(|| BadKeys::Modifier(name.to_owned()))? =
                true;
            key = rest;
        }
        let mut characters = key.chars();
        let key = match (characters.next(), characters.next()) {
            (Some(only), None) if !only.is_whitespace() && !only.is_control() => key,
            _ => key_name(key).ok_or_else(|| BadKeys::Key(key.to_owned()))?,
        };
        Ok(Self {
            modifiers,
            key: key.to_owned(),
        })
    }

    /// The chord that was read.
    pub fn chord(&self) -> Chord<'_> {
        Chord::new(self.modifiers, &self.key)
    }
}

/// `text` as keys typed one after another, written as the text they type.
///
/// `None` when it is the notation of a chord or the name of a key instead, or holds blanks.
pub fn typed_sequence(text: &str) -> Option<&str> {
    let chord = WrittenChord::read(text).is_ok_and(|read| {
        // A single character reads as a chord too, one that is the text it types.
        read.key != text
    });
    let named = key_name(text).is_some();
    let blank = text.chars().any(|c| c.is_whitespace() || c.is_control());
    (!(text.is_empty() || chord || named || blank)).then_some(text)
}

fn modifier<'a>(modifiers: &'a mut Modifiers, name: &str) -> Option<&'a mut bool> {
    match name.to_ascii_lowercase().as_str() {
        "ctrl" => Some(&mut modifiers.control),
        "alt" => Some(&mut modifiers.alt),
        "shift" => Some(&mut modifiers.shift),
        "cmd" | "super" => Some(&mut modifiers.platform),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::strip_keys::{ALT, ALT_SHIFT, CMD};

    fn pressed(text: &str) -> (Modifiers, String) {
        let read = WrittenChord::pressed(text).unwrap_or_else(|bad| panic!("{text}: {bad}"));
        (read.modifiers, read.key)
    }

    #[test]
    fn a_chord_is_its_modifiers_and_its_key() {
        for (text, modifiers, key) in [
            ("h", Modifiers::default(), "h"),
            ("alt+shift+h", ALT_SHIFT, "h"),
            ("shift+alt+h", ALT_SHIFT, "h"),
            ("cmd+w", CMD, "w"),
            ("super+w", CMD, "w"),
            ("Cmd+Enter", CMD, "enter"),
            ("alt+page_up", ALT, "page_up"),
            ("alt+f5", ALT, "f5"),
        ] {
            assert_eq!(pressed(text), (modifiers, key.to_owned()), "{text}");
        }
    }

    #[test]
    fn a_capital_letter_is_the_letter_with_shift() {
        assert_eq!(pressed("alt+H"), (ALT_SHIFT, "h".to_owned()));
        assert_eq!(pressed("alt+Ж"), (ALT_SHIFT, "ж".to_owned()));
        assert_eq!(pressed("alt+İ"), (ALT_SHIFT, "i".to_owned()));
    }

    #[test]
    fn the_plus_key_can_be_written() {
        assert_eq!(pressed("+"), (Modifiers::default(), "+".to_owned()));
        assert_eq!(pressed("cmd++"), (CMD, "+".to_owned()));
    }

    #[test]
    fn what_names_no_key_is_refused_with_the_reason() {
        for (text, bad) in [
            ("hyper+h", BadKeys::Modifier("hyper".to_owned())),
            ("alt+return", BadKeys::Key("return".to_owned())),
            ("alt", BadKeys::Key("alt".to_owned())),
            ("alt+", BadKeys::Key("alt+".to_owned())),
            ("alt+ ", BadKeys::Key(" ".to_owned())),
            ("", BadKeys::Key(String::new())),
        ] {
            assert_eq!(WrittenChord::pressed(text), Err(bad), "{text:?}");
        }
    }

    #[test]
    fn a_key_read_as_typed_keeps_its_case_and_takes_no_shift() {
        let capital = WrittenChord::typed("V").unwrap();
        assert_eq!(capital.chord().key, "V");
        assert_eq!(capital.chord().modifiers, Modifiers::default());
        assert_eq!(WrittenChord::typed("shift+v"), Err(BadKeys::Shift));
        assert_eq!(WrittenChord::typed("escape"), Err(BadKeys::Escape));
    }

    #[test]
    fn a_sequence_is_the_text_its_keys_type() {
        for text in ["j", "gg", "G", "+", "/"] {
            assert_eq!(typed_sequence(text), Some(text));
        }
    }

    #[test]
    fn a_chord_a_key_name_or_a_blank_is_no_sequence() {
        for text in ["", "ctrl+d", "down", "g g"] {
            assert_eq!(typed_sequence(text), None, "{text:?}");
        }
    }
}
