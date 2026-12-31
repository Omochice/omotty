//! What the user can have otherwise than omotty has it from the start.

use std::fmt;
use std::time::Duration;

use url::Url;

use crate::domain::action_name::NamedAction;
use crate::domain::axis::Axis;
use crate::domain::bindings::Bindings;
use crate::domain::copy_mode_keys::CopyKeys;
use crate::domain::font_size::FontSize;
use crate::domain::key_notation::{BadKeys, WrittenChord, typed_sequence};
use crate::domain::page_keys::PageKeys;
use crate::domain::sequences::Sequences;
use crate::domain::strip_keys::{Chord, Modifiers, StripAction, strip_bindings};
use crate::domain::terminal_keys::{TerminalAction, terminal_bindings};

/// Long enough to notice what was closed, and short enough that a program the user meant to end does not go on for long.
const BRING_BACK_WITHIN: Duration = Duration::from_secs(60);

const DEFAULT_HOME: &str = "https://duckduckgo.com/";

/// How the columns are placed in the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Columns {
    /// Below one another in a tall window, and side by side in any other.
    #[default]
    FollowWindow,
    /// Side by side whatever the shape of the window.
    SideBySide,
    /// Below one another whatever the shape of the window.
    Stacked,
}

impl Columns {
    /// The axis the strip runs along where the shape of the window asks for `window`.
    pub fn axis(self, window: Axis) -> Axis {
        match self {
            Self::FollowWindow => window,
            Self::SideBySide => Axis::Horizontal,
            Self::Stacked => Axis::Vertical,
        }
    }
}

/// What the user chose, or omotty's own choice where they chose nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// The page a new page column opens on.
    pub home: Url,
    /// How the columns are placed.
    pub columns: Columns,
    /// Which keys ask for what.
    pub keys: Keys,
    /// How large the text of the terminals is at the start.
    pub font_size: FontSize,
    /// Whether a program in a terminal may put text on the clipboard.
    pub programs_copy: bool,
    /// How long a closed column can be brought back, its terminal going on meanwhile, or zero for not at all.
    pub bring_back_within: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            home: Url::parse(DEFAULT_HOME).expect("the default home is a valid URL"),
            columns: Columns::default(),
            keys: Keys::default(),
            font_size: FontSize::default(),
            programs_copy: false,
            bring_back_within: BRING_BACK_WITHIN,
        }
    }
}

/// The keys omotty answers to, by where they work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys {
    /// Everywhere, ahead of all others.
    pub strip: Bindings<StripAction>,
    /// On a terminal.
    pub terminal: Bindings<TerminalAction>,
    /// On a page.
    pub page: PageKeys,
    /// In the copy mode of a terminal.
    pub copy_mode: CopyKeys,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            strip: strip_bindings(),
            terminal: terminal_bindings(),
            page: PageKeys::default(),
            copy_mode: CopyKeys::default(),
        }
    }
}

/// Where a key works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPlace {
    /// Where [`Keys::strip`] do.
    Strip,
    /// Where [`Keys::terminal`] do.
    Terminal,
    /// Where [`Keys::page`] do.
    Page,
    /// Where [`Keys::copy_mode`] do.
    CopyMode,
}

/// Why a key the user chose for an action cannot have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadBinding {
    /// The keys are not written as keys are at that place.
    Keys(BadKeys),
    /// No action has this name at that place.
    Action(String),
}

impl fmt::Display for BadBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Keys(bad) => bad.fmt(f),
            Self::Action(name) => write!(f, "there is no action \"{name}\""),
        }
    }
}

/// The name that stands for no action, so that a key omotty has bound from the start can be given back.
pub const UNBIND: &str = "unbind";

impl Keys {
    /// What the strip does with `keys` as the user writes them, which keeps them from every other place.
    pub fn taken_by_strip(&self, keys: &str) -> Option<StripAction> {
        let written = WrittenChord::pressed(keys).ok()?;
        self.strip.action(written.chord())
    }

    /// Has `keys` ask for the action named `action` at `place`, or for nothing when that is `unbind`.
    ///
    /// # Errors
    /// Fails when `keys` or `action` name nothing there, which leaves every key as it was.
    pub fn set(&mut self, place: KeyPlace, keys: &str, action: &str) -> Result<(), BadBinding> {
        match place {
            KeyPlace::Strip => set_chord(&mut self.strip, &pressed(keys)?, action),
            KeyPlace::Terminal => set_chord(&mut self.terminal, &pressed(keys)?, action),
            KeyPlace::CopyMode => {
                if let Some(keys) = typed_sequence(keys) {
                    return set_sequence(&mut self.copy_mode.typed, keys, action);
                }
                let chord = WrittenChord::typed(keys).map_err(BadBinding::Keys)?;
                set_chord(&mut self.copy_mode.pressed, &chord, action)
            }
            KeyPlace::Page => {
                if let Some(keys) = typed_sequence(keys) {
                    return set_sequence(&mut self.page.typed, keys, action);
                }
                let chord = pressed(keys)?;
                if chord.chord().key == "escape" {
                    return Err(BadBinding::Keys(BadKeys::Escape));
                }
                set_chord(&mut self.page.pressed, &chord, action)
            }
        }
    }
}

fn pressed(keys: &str) -> Result<WrittenChord, BadBinding> {
    let written = WrittenChord::pressed(keys).map_err(BadBinding::Keys)?;
    // Refused on the strip and on terminals as well, whose keys are looked up before copy mode or a page sees the press.
    if written.chord() == Chord::new(Modifiers::default(), "escape") {
        return Err(BadBinding::Keys(BadKeys::Escape));
    }
    Ok(written)
}

fn set_chord<A: NamedAction>(
    bindings: &mut Bindings<A>,
    written: &WrittenChord,
    action: &str,
) -> Result<(), BadBinding> {
    match named(action)? {
        Some(action) => bindings.bind(written.chord(), action),
        None => bindings.unbind(written.chord()),
    }
    Ok(())
}

fn set_sequence<A: NamedAction>(
    sequences: &mut Sequences<A>,
    keys: &str,
    action: &str,
) -> Result<(), BadBinding> {
    match named(action)? {
        Some(action) => sequences.bind(keys, action),
        None => sequences.unbind(keys),
    }
    Ok(())
}

/// The action called `name`, or `None` when that says to bind nothing.
fn named<A: NamedAction>(name: &str) -> Result<Option<A>, BadBinding> {
    if name == UNBIND {
        return Ok(None);
    }
    A::named(name)
        .map(Some)
        .ok_or_else(|| BadBinding::Action(name.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::axis::Side;
    use crate::domain::copy_mode_keys::CopyCommand;
    use crate::domain::page_keys::PageCommand;
    use crate::domain::scroll::Scroll;
    use crate::domain::sequences::Typed;
    use crate::domain::strip_keys::{ALT, ALT_SHIFT, CMD};

    #[test]
    fn the_default_home_is_an_address() {
        assert_eq!(Settings::default().home.as_str(), DEFAULT_HOME);
    }

    fn alt(key: &str) -> Chord<'_> {
        Chord::new(ALT, key)
    }

    #[test]
    fn a_key_is_added_replaced_or_given_back() {
        let mut keys = Keys::default();
        keys.set(KeyPlace::Strip, "alt+left", "focus-left").unwrap();
        keys.set(KeyPlace::Strip, "alt+c", "close").unwrap();
        keys.set(KeyPlace::Strip, "alt+up", "move-up").unwrap();
        keys.set(KeyPlace::Strip, "alt+b", "unbind").unwrap();
        assert_eq!(
            keys.strip.action(alt("left")),
            Some(StripAction::Focus(Side::Left))
        );
        assert_eq!(keys.strip.action(alt("c")), Some(StripAction::Close));
        assert_eq!(
            keys.strip.action(alt("up")),
            Some(StripAction::Move(Side::Up))
        );
        assert_eq!(keys.strip.action(alt("b")), None);
        assert_eq!(
            keys.strip.action(alt("h")),
            Some(StripAction::Focus(Side::Left))
        );
    }

    #[test]
    fn a_symbol_typed_with_shift_is_bound_with_or_without_naming_shift() {
        // The key of the question mark on American keyboards.
        let press = Chord {
            shifted: Some("?"),
            ..Chord::new(ALT_SHIFT, "/")
        };
        for written in ["alt+?", "alt+shift+?", "alt+shift+/"] {
            let mut keys = Keys::default();
            keys.set(KeyPlace::Strip, written, "find-column").unwrap();
            assert_eq!(
                keys.strip.action(press),
                Some(StripAction::FindColumn),
                "{written}"
            );
            assert_eq!(keys.strip.action(alt("/")), None, "{written}");
        }
    }

    #[test]
    fn a_chord_of_the_user_comes_before_one_bound_from_the_start_that_the_press_answers_to_as_well()
    {
        // On Japanese keyboards, where both presses make the text larger from the start.
        for (written, key, typed) in [("cmd++", ";", "+"), ("cmd+shift+-", "-", "=")] {
            let press = Chord {
                shifted: Some(typed),
                ..Chord::new(Modifiers { shift: true, ..CMD }, key)
            };
            let mut keys = Keys::default();
            keys.set(KeyPlace::Strip, written, "close").unwrap();
            assert_eq!(
                keys.strip.action(press),
                Some(StripAction::Close),
                "{written}"
            );
        }
    }

    #[test]
    fn unbinding_a_chord_gives_its_press_back_by_whichever_name_it_goes() {
        // The key of the plus on American keyboards, which makes the text larger from the start by either name.
        let press = Chord {
            shifted: Some("+"),
            ..Chord::new(Modifiers { shift: true, ..CMD }, "=")
        };
        for written in ["cmd+shift+=", "cmd++"] {
            let mut keys = Keys::default();
            keys.set(KeyPlace::Strip, written, UNBIND).unwrap();
            assert_eq!(keys.strip.action(press), None, "{written}");
        }
    }

    #[test]
    fn each_place_has_its_own_keys_and_actions() {
        let mut keys = Keys::default();
        keys.set(KeyPlace::Terminal, "alt+v", "copy-mode").unwrap();
        keys.set(KeyPlace::Page, "ge", "bottom").unwrap();
        keys.set(KeyPlace::Page, "G", "unbind").unwrap();
        keys.set(KeyPlace::Page, "alt+u", "top").unwrap();
        keys.set(KeyPlace::CopyMode, "y", "unbind").unwrap();
        keys.set(KeyPlace::CopyMode, "yy", "copy").unwrap();
        keys.set(KeyPlace::CopyMode, "ctrl+y", "copy").unwrap();
        assert_eq!(
            keys.terminal.action(alt("v")),
            Some(TerminalAction::CopyMode)
        );
        assert_eq!(
            keys.page.typed.typed("ge"),
            Typed::Complete(PageCommand::Scroll(Scroll::Bottom))
        );
        assert_eq!(keys.page.typed.typed("G"), Typed::Unbound);
        assert_eq!(
            keys.page.pressed.action(alt("u")),
            Some(PageCommand::Scroll(Scroll::Top))
        );
        assert_eq!(
            keys.copy_mode.typed.typed("yy"),
            Typed::Complete(CopyCommand::Copy)
        );
        let control_y = WrittenChord::typed("ctrl+y").unwrap();
        assert_eq!(
            keys.copy_mode.pressed.action(control_y.chord()),
            Some(CopyCommand::Copy)
        );
    }

    #[test]
    fn no_chord_of_a_terminal_or_a_page_is_hidden_by_one_of_the_strip_from_the_start() {
        let keys = Keys::default();
        for chord in keys.terminal.chords().chain(keys.page.pressed.chords()) {
            assert_eq!(keys.strip.action(chord), None, "{chord:?}");
        }
    }

    #[test]
    fn the_strip_takes_the_keys_it_has_however_they_are_written() {
        let mut keys = Keys::default();
        for (written, taken) in [
            ("alt+j", Some(StripAction::Focus(Side::Down))),
            ("alt+shift+j", Some(StripAction::Move(Side::Down))),
            ("alt+J", Some(StripAction::Move(Side::Down))),
            ("alt+v", None),
            ("gg", None),
        ] {
            assert_eq!(keys.taken_by_strip(written), taken, "{written}");
        }
        keys.set(KeyPlace::Strip, "alt+j", UNBIND).unwrap();
        assert_eq!(keys.taken_by_strip("alt+j"), None);
    }

    #[test]
    fn escape_alone_cannot_be_taken_from_copy_mode_and_the_fields_of_pages() {
        let mut keys = Keys::default();
        for (place, action) in [
            (KeyPlace::Strip, "focus-right"),
            (KeyPlace::Terminal, "copy"),
            (KeyPlace::Page, "top"),
            (KeyPlace::CopyMode, "copy"),
        ] {
            let refused = keys.set(place, "escape", action);
            assert_eq!(refused, Err(BadBinding::Keys(BadKeys::Escape)), "{place:?}");
        }
        assert_eq!(keys, Keys::default());
    }

    #[test]
    fn escape_held_with_a_modifier_can_be_bound_on_the_strip_and_on_a_terminal() {
        let mut keys = Keys::default();
        keys.set(KeyPlace::Strip, "alt+escape", "close").unwrap();
        keys.set(KeyPlace::Terminal, "shift+escape", "copy-mode")
            .unwrap();
        assert_eq!(keys.strip.action(alt("escape")), Some(StripAction::Close));
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        assert_eq!(
            keys.terminal.action(Chord::new(shift, "escape")),
            Some(TerminalAction::CopyMode)
        );
    }

    #[test]
    fn a_name_that_means_nothing_at_its_place_changes_no_key() {
        let mut keys = Keys::default();
        for (place, written, action, bad) in [
            (
                KeyPlace::Strip,
                "alt+c",
                "paste",
                BadBinding::Action("paste".to_owned()),
            ),
            (
                KeyPlace::Terminal,
                "hyper+c",
                "paste",
                BadBinding::Keys(BadKeys::Modifier("hyper".to_owned())),
            ),
            (
                KeyPlace::Page,
                "escape",
                "half-page-down",
                BadBinding::Keys(BadKeys::Escape),
            ),
            (
                KeyPlace::CopyMode,
                "shift+v",
                "select-rows",
                BadBinding::Keys(BadKeys::Shift),
            ),
        ] {
            assert_eq!(keys.set(place, written, action), Err(bad));
        }
        assert_eq!(keys, Keys::default());
    }
}
