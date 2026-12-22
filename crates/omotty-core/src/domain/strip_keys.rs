//! The chords that change the strip of columns.

use crate::domain::action_name::NamedAction;
use crate::domain::bindings::Bindings;

/// The modifier keys held down with a key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// Control.
    pub control: bool,
    /// Alt, which is Option on macOS.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// Command on macOS.
    pub platform: bool,
    /// Fn.
    pub function: bool,
}

/// A key pressed together with modifier keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord<'a> {
    /// The modifier keys held down.
    pub modifiers: Modifiers,
    /// The text the key types with modifiers left out, such as `"h"` for Alt-Shift-H, or its [`crate::domain::key_input::Key::name`].
    pub key: &'a str,
}

/// A change to the column strip that a keystroke asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripAction {
    /// Asks for [`crate::domain::strip::Strip::focus_left`].
    FocusLeft,
    /// Asks for [`crate::domain::strip::Strip::focus_right`].
    FocusRight,
    /// Asks for [`crate::domain::strip::Strip::move_left`].
    MoveLeft,
    /// Asks for [`crate::domain::strip::Strip::move_right`].
    MoveRight,
    /// Asks for a new pane to be opened with [`crate::domain::strip::Strip::open`].
    Open,
    /// Asks for [`crate::domain::strip::Strip::close_focused`].
    Close,
    /// Asks for [`crate::domain::strip::Strip::cycle_width`].
    CycleWidth,
    /// Asks for a page to be opened with [`crate::domain::strip::Strip::open`].
    OpenPage,
}

impl NamedAction for StripAction {
    const NAMES: &'static [(&'static str, Self)] = &[
        ("focus-left", Self::FocusLeft),
        ("focus-right", Self::FocusRight),
        ("move-left", Self::MoveLeft),
        ("move-right", Self::MoveRight),
        ("open-terminal", Self::Open),
        ("open-page", Self::OpenPage),
        ("close", Self::Close),
        ("cycle-width", Self::CycleWidth),
    ];
}

/// The chords bound to strip actions unless the user says otherwise.
pub fn strip_bindings() -> Bindings<StripAction> {
    let bound = |modifiers, key, action| (Chord { modifiers, key }, action);
    Bindings::new(&[
        bound(ALT, "h", StripAction::FocusLeft),
        bound(ALT, "l", StripAction::FocusRight),
        bound(ALT_SHIFT, "h", StripAction::MoveLeft),
        bound(ALT_SHIFT, "l", StripAction::MoveRight),
        bound(ALT, "f", StripAction::CycleWidth),
        bound(ALT, "c", StripAction::Open),
        bound(ALT, "b", StripAction::OpenPage),
        bound(CMD, "w", StripAction::Close),
    ])
}

/// Alt held alone, which is what omotty's own chords are pressed with.
pub(crate) const ALT: Modifiers = Modifiers {
    control: false,
    alt: true,
    shift: false,
    platform: false,
    function: false,
};

/// Alt and Shift held together.
pub(crate) const ALT_SHIFT: Modifiers = Modifiers { shift: true, ..ALT };

/// Shift held alone.
pub(crate) const SHIFT: Modifiers = Modifiers {
    alt: false,
    ..ALT_SHIFT
};

/// Command held alone, which macOS applications press their shortcuts with.
pub(crate) const CMD: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: true,
    function: false,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(chord: Chord<'_>) -> Option<StripAction> {
        strip_bindings().action(chord)
    }

    fn keystroke(key: &str, modifiers: Modifiers) -> Chord<'_> {
        Chord { modifiers, key }
    }

    #[test]
    fn alt_h_and_l_move_focus() {
        assert_eq!(asked(keystroke("h", ALT)), Some(StripAction::FocusLeft));
        assert_eq!(asked(keystroke("l", ALT)), Some(StripAction::FocusRight));
    }

    #[test]
    fn adding_shift_moves_the_column_instead_of_focus() {
        assert_eq!(
            asked(keystroke("h", ALT_SHIFT)),
            Some(StripAction::MoveLeft)
        );
        assert_eq!(
            asked(keystroke("l", ALT_SHIFT)),
            Some(StripAction::MoveRight)
        );
    }

    #[test]
    fn alt_c_opens_and_cmd_w_closes_a_column() {
        assert_eq!(asked(keystroke("c", ALT)), Some(StripAction::Open));
        assert_eq!(asked(keystroke("w", CMD)), Some(StripAction::Close));
    }

    #[test]
    fn alt_b_opens_a_page() {
        assert_eq!(asked(keystroke("b", ALT)), Some(StripAction::OpenPage));
    }

    #[test]
    fn alt_f_cycles_the_column_width() {
        assert_eq!(asked(keystroke("f", ALT)), Some(StripAction::CycleWidth));
    }

    #[test]
    fn keys_without_the_exact_modifiers_go_to_the_pane() {
        let ctrl_alt = Modifiers {
            control: true,
            ..ALT
        };
        let cases = [
            keystroke("h", Modifiers::default()),
            keystroke("c", Modifiers::default()),
            keystroke("h", ctrl_alt),
            keystroke("l", CMD),
            keystroke(
                "c",
                Modifiers {
                    platform: true,
                    ..ALT
                },
            ),
            keystroke("f", ALT_SHIFT),
            keystroke("w", Modifiers { alt: true, ..CMD }),
        ];
        for case in cases {
            assert_eq!(asked(case), None, "{case:?}");
        }
    }
}
