//! The keys the wheel presses in a program that scrolls by itself.

use felis_protocol::messages::{Key, NamedKey};
use felis_protocol::messages::{KeyEvent, KeyEventKind, KeyLocation, KeyMods};
use omotty_core::port::terminals::PagerKey;

/// The key event of a press of `key`.
pub(crate) fn pager_key_event(key: PagerKey) -> KeyEvent {
    let key = match key {
        PagerKey::LineUp => NamedKey::ArrowUp,
        PagerKey::LineDown => NamedKey::ArrowDown,
        PagerKey::PageUp => NamedKey::PageUp,
        PagerKey::PageDown => NamedKey::PageDown,
    };
    KeyEvent {
        key: Key::Named(key),
        text: None,
        mods: KeyMods::empty(),
        kind: KeyEventKind::Press,
        location: KeyLocation::Standard,
    }
}
