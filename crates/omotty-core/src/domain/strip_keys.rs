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
    /// The key's name with modifiers left out, such as `"h"` for Ctrl-Alt-H.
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
}

/// The strip action bound to `chord`, or `None` when the chord belongs to the focused pane.
pub fn strip_action(chord: Chord<'_>) -> Option<StripAction> {
    let action = match (chord.modifiers, chord.key) {
        (CTRL_ALT, "h") => StripAction::FocusLeft,
        (CTRL_ALT, "l") => StripAction::FocusRight,
        (CTRL_ALT_SHIFT, "h") => StripAction::MoveLeft,
        (CTRL_ALT_SHIFT, "l") => StripAction::MoveRight,
        (CTRL_ALT, "/") => StripAction::CycleWidth,
        (CMD, "t") => StripAction::Open,
        (CMD, "w") => StripAction::Close,
        _ => return None,
    };
    Some(action)
}

const CTRL_ALT: Modifiers = Modifiers {
    control: true,
    alt: true,
    shift: false,
    platform: false,
    function: false,
};

const CTRL_ALT_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..CTRL_ALT
};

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

    const CTRL_ALT: Modifiers = Modifiers {
        control: true,
        alt: true,
        shift: false,
        platform: false,
        function: false,
    };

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
    fn ctrl_alt_h_and_l_move_focus() {
        assert_eq!(
            strip_action(keystroke("h", CTRL_ALT)),
            Some(StripAction::FocusLeft)
        );
        assert_eq!(
            strip_action(keystroke("l", CTRL_ALT)),
            Some(StripAction::FocusRight)
        );
    }

    #[test]
    fn adding_shift_moves_the_column_instead_of_focus() {
        let ctrl_alt_shift = Modifiers {
            shift: true,
            ..CTRL_ALT
        };
        assert_eq!(
            strip_action(keystroke("h", ctrl_alt_shift)),
            Some(StripAction::MoveLeft)
        );
        assert_eq!(
            strip_action(keystroke("l", ctrl_alt_shift)),
            Some(StripAction::MoveRight)
        );
    }

    #[test]
    fn cmd_t_opens_and_cmd_w_closes_a_column() {
        assert_eq!(strip_action(keystroke("t", CMD)), Some(StripAction::Open));
        assert_eq!(strip_action(keystroke("w", CMD)), Some(StripAction::Close));
    }

    #[test]
    fn ctrl_alt_slash_cycles_the_column_width() {
        assert_eq!(
            strip_action(keystroke("/", CTRL_ALT)),
            Some(StripAction::CycleWidth)
        );
    }

    #[test]
    fn keys_without_the_exact_modifiers_go_to_the_pane() {
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let cases = [
            keystroke("h", Modifiers::default()),
            keystroke("h", ctrl),
            keystroke("l", CMD),
            keystroke(
                "h",
                Modifiers {
                    platform: true,
                    ..CTRL_ALT
                },
            ),
            keystroke(
                "t",
                Modifiers {
                    control: true,
                    ..CMD
                },
            ),
            keystroke("w", Modifiers { alt: true, ..CMD }),
            keystroke(
                "/",
                Modifiers {
                    shift: true,
                    ..CTRL_ALT
                },
            ),
        ];
        for case in cases {
            assert_eq!(strip_action(case), None, "{case:?}");
        }
    }
}
