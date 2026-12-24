//! The chords that change the strip of columns.

use crate::domain::action_name::name_actions;
use crate::domain::axis::Side;
use crate::domain::bindings::Bindings;
use crate::domain::font_size::FontSizeChange;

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

impl Modifiers {
    /// Whether one is held that makes a key ask for something rather than type its text.
    pub fn make_command(self) -> bool {
        self.control || self.alt || self.platform
    }
}

/// A key pressed together with modifier keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord<'a> {
    /// The modifier keys held down.
    pub modifiers: Modifiers,
    /// The text the key types with modifiers left out, such as `"h"` for Alt-Shift-H, or its [`crate::domain::key_input::Key::name`].
    pub key: &'a str,
    /// The text the key types with Shift alone, such as `"?"`, while Shift is held and where that text is known.
    pub shifted: Option<&'a str>,
}

impl<'a> Chord<'a> {
    /// The chord of `key` pressed with `modifiers`.
    pub const fn new(modifiers: Modifiers, key: &'a str) -> Self {
        Self {
            modifiers,
            key,
            shifted: None,
        }
    }
}

/// A change to the column strip, or to all terminals in it, that a keystroke asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripAction {
    /// Asks for [`crate::domain::strip::Strip::focus_neighbour`] towards a side, and for nothing when that lies across the strip.
    Focus(Side),
    /// Asks for [`crate::domain::strip::Strip::move_focused`] towards a side, and for nothing when that lies across the strip.
    Move(Side),
    /// Asks for a new pane to be opened with [`crate::domain::strip::Strip::open`].
    Open,
    /// Asks for [`crate::domain::strip::Strip::close_focused`].
    Close,
    /// Asks for [`crate::domain::strip::Strip::cycle_share`].
    CycleShare,
    /// Asks for a page to be opened with [`crate::domain::strip::Strip::open`].
    OpenPage,
    /// Asks for the text of every terminal in another size.
    FontSize(FontSizeChange),
    /// Asks for the focus on the column of this number.
    FocusNumber(ColumnNumber),
    /// Asks for the focus on the dashboard.
    FocusDashboard,
    /// Asks for the focus back on the column that had it before.
    FocusPrevious,
    /// Asks for the prompt that finds a column by its name, or for it to go when it is open.
    FindColumn,
    /// Asks for the column the user closed last.
    BringBack,
    /// Asks for the terminal over the columns, or for it to go out of sight.
    DropDown,
}

impl StripAction {
    /// Whether asking for the action a second time takes back what the first did.
    pub fn takes_itself_back(self) -> bool {
        matches!(
            self,
            Self::FocusPrevious | Self::FindColumn | Self::DropDown
        )
    }
}

/// The place of a column counted from the start of the strip, with the dashboard left out.
// An enum rather than a number, so that the compiler can tell that every one of them has a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnNumber {
    One,
    Two,
    Three,
    Four,
    Five,
    Six,
    Seven,
    Eight,
    Nine,
}

impl ColumnNumber {
    /// How many columns are before this one, the dashboard not counted.
    pub fn index(self) -> usize {
        self as usize
    }
}

name_actions!(StripAction {
    Focus(Side::Left) => "focus-left",
    Focus(Side::Right) => "focus-right",
    Focus(Side::Up) => "focus-up",
    Focus(Side::Down) => "focus-down",
    Move(Side::Left) => "move-left",
    Move(Side::Right) => "move-right",
    Move(Side::Up) => "move-up",
    Move(Side::Down) => "move-down",
    Open => "open-terminal",
    OpenPage => "open-page",
    Close => "close",
    // Not named after the share, as the settings files there are would lose their key.
    CycleShare => "cycle-width",
    FontSize(FontSizeChange::Larger) => "font-larger",
    FontSize(FontSizeChange::Smaller) => "font-smaller",
    FontSize(FontSizeChange::Reset) => "font-reset",
    FocusNumber(ColumnNumber::One) => "focus-1",
    FocusNumber(ColumnNumber::Two) => "focus-2",
    FocusNumber(ColumnNumber::Three) => "focus-3",
    FocusNumber(ColumnNumber::Four) => "focus-4",
    FocusNumber(ColumnNumber::Five) => "focus-5",
    FocusNumber(ColumnNumber::Six) => "focus-6",
    FocusNumber(ColumnNumber::Seven) => "focus-7",
    FocusNumber(ColumnNumber::Eight) => "focus-8",
    FocusNumber(ColumnNumber::Nine) => "focus-9",
    FocusDashboard => "focus-dashboard",
    FocusPrevious => "focus-previous",
    FindColumn => "find-column",
    BringBack => "bring-back",
    DropDown => "drop-down",
});

/// The chords bound to strip actions unless the user says otherwise.
pub fn strip_bindings() -> Bindings<StripAction> {
    let bound = |modifiers, key, action| (Chord::new(modifiers, key), action);
    Bindings::new(&[
        bound(ALT, "h", StripAction::Focus(Side::Left)),
        bound(ALT, "j", StripAction::Focus(Side::Down)),
        bound(ALT, "k", StripAction::Focus(Side::Up)),
        bound(ALT, "l", StripAction::Focus(Side::Right)),
        bound(ALT_SHIFT, "h", StripAction::Move(Side::Left)),
        bound(ALT_SHIFT, "j", StripAction::Move(Side::Down)),
        bound(ALT_SHIFT, "k", StripAction::Move(Side::Up)),
        bound(ALT_SHIFT, "l", StripAction::Move(Side::Right)),
        bound(ALT, "f", StripAction::CycleShare),
        bound(ALT, "c", StripAction::Open),
        bound(ALT, "b", StripAction::OpenPage),
        bound(CMD, "w", StripAction::Close),
        bound(CMD_SHIFT, "t", StripAction::BringBack),
        // A chord names its key without Shift, so the plus sign is on another key for each layout: the equals sign on American keyboards, where people leave Shift out too, and the semicolon on Japanese ones.
        bound(CMD, "=", LARGER),
        bound(CMD_SHIFT, "=", LARGER),
        bound(CMD_SHIFT, ";", LARGER),
        bound(CMD, "+", LARGER),
        bound(CMD, "-", StripAction::FontSize(FontSizeChange::Smaller)),
        bound(CMD, "0", StripAction::FontSize(FontSizeChange::Reset)),
        bound(ALT, "1", StripAction::FocusNumber(ColumnNumber::One)),
        bound(ALT, "2", StripAction::FocusNumber(ColumnNumber::Two)),
        bound(ALT, "3", StripAction::FocusNumber(ColumnNumber::Three)),
        bound(ALT, "4", StripAction::FocusNumber(ColumnNumber::Four)),
        bound(ALT, "5", StripAction::FocusNumber(ColumnNumber::Five)),
        bound(ALT, "6", StripAction::FocusNumber(ColumnNumber::Six)),
        bound(ALT, "7", StripAction::FocusNumber(ColumnNumber::Seven)),
        bound(ALT, "8", StripAction::FocusNumber(ColumnNumber::Eight)),
        bound(ALT, "9", StripAction::FocusNumber(ColumnNumber::Nine)),
        // The digit left over, as the dashboard is the one column without a number.
        bound(ALT, "0", StripAction::FocusDashboard),
        bound(ALT, "a", StripAction::FocusPrevious),
        bound(ALT, "g", StripAction::FindColumn),
        bound(ALT, "t", StripAction::DropDown),
    ])
}

const LARGER: StripAction = StripAction::FontSize(FontSizeChange::Larger);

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

/// Command and Shift held together.
const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..CMD };

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(chord: Chord<'_>) -> Option<StripAction> {
        strip_bindings().action(chord)
    }

    fn keystroke(key: &str, modifiers: Modifiers) -> Chord<'_> {
        Chord::new(modifiers, key)
    }

    const SIDES: [(&str, Side); 4] = [
        ("h", Side::Left),
        ("j", Side::Down),
        ("k", Side::Up),
        ("l", Side::Right),
    ];

    #[test]
    fn alt_with_the_letters_vim_moves_by_moves_the_focus_to_that_side() {
        for (key, side) in SIDES {
            let asked = asked(keystroke(key, ALT));
            assert_eq!(asked, Some(StripAction::Focus(side)), "{key}");
        }
    }

    #[test]
    fn adding_shift_moves_the_column_instead_of_focus() {
        for (key, side) in SIDES {
            let asked = asked(keystroke(key, ALT_SHIFT));
            assert_eq!(asked, Some(StripAction::Move(side)), "{key}");
        }
    }

    #[test]
    fn alt_c_opens_and_cmd_w_closes_a_column() {
        assert_eq!(asked(keystroke("c", ALT)), Some(StripAction::Open));
        assert_eq!(asked(keystroke("w", CMD)), Some(StripAction::Close));
    }

    #[test]
    fn shift_cmd_t_brings_a_closed_column_back() {
        let asked = asked(keystroke("t", CMD_SHIFT));
        assert_eq!(asked, Some(StripAction::BringBack));
    }

    #[test]
    fn alt_b_opens_a_page() {
        assert_eq!(asked(keystroke("b", ALT)), Some(StripAction::OpenPage));
    }

    #[test]
    fn alt_f_cycles_the_share_of_the_column() {
        assert_eq!(asked(keystroke("f", ALT)), Some(StripAction::CycleShare));
    }

    #[test]
    fn cmd_with_plus_minus_and_zero_change_the_font_size() {
        let changes = [
            ("=", CMD, FontSizeChange::Larger),
            ("=", CMD_SHIFT, FontSizeChange::Larger),
            (";", CMD_SHIFT, FontSizeChange::Larger),
            ("+", CMD, FontSizeChange::Larger),
            ("-", CMD, FontSizeChange::Smaller),
            ("0", CMD, FontSizeChange::Reset),
        ];
        for (key, modifiers, change) in changes {
            assert_eq!(
                asked(keystroke(key, modifiers)),
                Some(StripAction::FontSize(change)),
                "{key}"
            );
        }
    }

    #[test]
    fn alt_with_a_digit_jumps_to_the_column_of_that_number_and_with_zero_to_the_dashboard() {
        for (key, before_it) in [("1", 0), ("5", 4), ("9", 8)] {
            let Some(StripAction::FocusNumber(number)) = asked(keystroke(key, ALT)) else {
                panic!("{key} jumps to no column");
            };
            assert_eq!(number.index(), before_it);
        }
        assert_eq!(
            asked(keystroke("0", ALT)),
            Some(StripAction::FocusDashboard)
        );
    }

    #[test]
    fn alt_a_goes_back_to_the_column_before() {
        assert_eq!(asked(keystroke("a", ALT)), Some(StripAction::FocusPrevious));
    }

    #[test]
    fn alt_t_brings_up_the_terminal_over_the_columns() {
        assert_eq!(asked(keystroke("t", ALT)), Some(StripAction::DropDown));
    }

    #[test]
    fn alt_g_finds_a_column() {
        assert_eq!(asked(keystroke("g", ALT)), Some(StripAction::FindColumn));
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
