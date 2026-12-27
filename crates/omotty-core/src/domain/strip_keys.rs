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
    /// The key's name with modifiers left out, such as `"h"` for Alt-Shift-H.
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

/// The strip action bound to `chord`, or `None` when the chord belongs to the focused pane.
pub fn strip_action(chord: Chord<'_>) -> Option<StripAction> {
    let action = match (chord.modifiers, chord.key) {
        (ALT, "h") => StripAction::FocusLeft,
        (ALT, "l") => StripAction::FocusRight,
        (ALT_SHIFT, "h") => StripAction::MoveLeft,
        (ALT_SHIFT, "l") => StripAction::MoveRight,
        (ALT, "f") => StripAction::CycleWidth,
        (ALT, "c") => StripAction::Open,
        (ALT, "b") => StripAction::OpenPage,
        (CMD, "w") => StripAction::Close,
        _ => return None,
    };
    Some(action)
}

/// Alt held alone, which is what omotty's own chords are pressed with.
pub(crate) const ALT: Modifiers = Modifiers {
    control: false,
    alt: true,
    shift: false,
    platform: false,
    function: false,
};

const ALT_SHIFT: Modifiers = Modifiers { shift: true, ..ALT };

const CMD: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: true,
    function: false,
};

#[cfg(test)]
mod tests {
    use super::*;

    const ALT: Modifiers = Modifiers {
        control: false,
        alt: true,
        shift: false,
        platform: false,
        function: false,
    };

    const ALT_SHIFT: Modifiers = Modifiers { shift: true, ..ALT };

    const CMD: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: false,
        platform: true,
        function: false,
    };

    fn keystroke(key: &str, modifiers: Modifiers) -> Chord<'_> {
        Chord { modifiers, key }
    }

    #[test]
    fn alt_h_and_l_move_focus() {
        assert_eq!(
            strip_action(keystroke("h", ALT)),
            Some(StripAction::FocusLeft)
        );
        assert_eq!(
            strip_action(keystroke("l", ALT)),
            Some(StripAction::FocusRight)
        );
    }

    #[test]
    fn adding_shift_moves_the_column_instead_of_focus() {
        assert_eq!(
            strip_action(keystroke("h", ALT_SHIFT)),
            Some(StripAction::MoveLeft)
        );
        assert_eq!(
            strip_action(keystroke("l", ALT_SHIFT)),
            Some(StripAction::MoveRight)
        );
    }

    #[test]
    fn alt_c_opens_and_cmd_w_closes_a_column() {
        assert_eq!(strip_action(keystroke("c", ALT)), Some(StripAction::Open));
        assert_eq!(strip_action(keystroke("w", CMD)), Some(StripAction::Close));
    }

    #[test]
    fn alt_b_opens_a_page() {
        assert_eq!(
            strip_action(keystroke("b", ALT)),
            Some(StripAction::OpenPage)
        );
    }

    #[test]
    fn alt_f_cycles_the_column_width() {
        assert_eq!(
            strip_action(keystroke("f", ALT)),
            Some(StripAction::CycleWidth)
        );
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
            assert_eq!(strip_action(case), None, "{case:?}");
        }
    }
}
