//! The keys that run copy mode, bound as Vim binds its own.

use crate::domain::action_name::name_actions;
use crate::domain::bindings::Bindings;
use crate::domain::copy_mode::{Motion, SelectionKind};
use crate::domain::key_input::{Key, KeyInput};
use crate::domain::sequences::{Sequences, Typed, Typing};
use crate::domain::strip_keys::{CMD, Chord, Modifiers};
use crate::domain::text_search::Direction;

/// What a key asks of copy mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyCommand {
    /// Moves the cursor.
    Go(Motion),
    /// Starts, stops or changes the selection.
    Select(SelectionKind),
    /// Asks for text to look for.
    Search(Direction),
    /// Goes to the next match of the last search.
    NextMatch,
    /// Goes to the match before.
    PreviousMatch,
    /// Copies the selection and leaves.
    Copy,
    /// Leaves without copying.
    Leave,
}

name_actions!(CopyCommand {
    Go(Motion::Left) => "left",
    Go(Motion::Down) => "down",
    Go(Motion::Up) => "up",
    Go(Motion::Right) => "right",
    Go(Motion::RowStart) => "row-start",
    Go(Motion::RowEnd) => "row-end",
    Go(Motion::NextWord) => "next-word",
    Go(Motion::PreviousWord) => "previous-word",
    Go(Motion::WordEnd) => "word-end",
    Go(Motion::HalfScreenDown) => "half-screen-down",
    Go(Motion::HalfScreenUp) => "half-screen-up",
    Go(Motion::ScreenDown) => "screen-down",
    Go(Motion::ScreenUp) => "screen-up",
    Go(Motion::ScreenTop) => "screen-top",
    Go(Motion::ScreenMiddle) => "screen-middle",
    Go(Motion::ScreenBottom) => "screen-bottom",
    Go(Motion::FirstRow) => "top",
    Go(Motion::LastRow) => "bottom",
    Select(SelectionKind::Characters) => "select-characters",
    Select(SelectionKind::Rows) => "select-rows",
    Search(Direction::Down) => "search-down",
    Search(Direction::Up) => "search-up",
    NextMatch => "next-match",
    PreviousMatch => "previous-match",
    Copy => "copy",
    Leave => "leave",
});

/// The keys that ask for copy-mode commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyKeys {
    /// Those that go by the text they type, one after another.
    pub typed: Sequences<CopyCommand>,
    /// Those held with a modifier or typing no text, each by itself.
    pub pressed: Bindings<CopyCommand>,
}

impl Default for CopyKeys {
    fn default() -> Self {
        let held = |modifiers, key, command| (Chord::new(modifiers, key), command);
        Self {
            typed: Sequences::new(&[
                ("h", CopyCommand::Go(Motion::Left)),
                ("j", CopyCommand::Go(Motion::Down)),
                ("k", CopyCommand::Go(Motion::Up)),
                ("l", CopyCommand::Go(Motion::Right)),
                ("0", CopyCommand::Go(Motion::RowStart)),
                ("$", CopyCommand::Go(Motion::RowEnd)),
                ("w", CopyCommand::Go(Motion::NextWord)),
                ("b", CopyCommand::Go(Motion::PreviousWord)),
                ("e", CopyCommand::Go(Motion::WordEnd)),
                // Vim takes these two with Control, and a page takes them bare, so both are bound.
                ("d", CopyCommand::Go(Motion::HalfScreenDown)),
                ("u", CopyCommand::Go(Motion::HalfScreenUp)),
                ("H", CopyCommand::Go(Motion::ScreenTop)),
                ("M", CopyCommand::Go(Motion::ScreenMiddle)),
                ("L", CopyCommand::Go(Motion::ScreenBottom)),
                ("gg", CopyCommand::Go(Motion::FirstRow)),
                ("G", CopyCommand::Go(Motion::LastRow)),
                ("v", CopyCommand::Select(SelectionKind::Characters)),
                ("V", CopyCommand::Select(SelectionKind::Rows)),
                ("/", CopyCommand::Search(Direction::Down)),
                ("?", CopyCommand::Search(Direction::Up)),
                ("n", CopyCommand::NextMatch),
                ("N", CopyCommand::PreviousMatch),
                ("y", CopyCommand::Copy),
                ("q", CopyCommand::Leave),
            ]),
            pressed: Bindings::new(&[
                held(CONTROL, "d", CopyCommand::Go(Motion::HalfScreenDown)),
                held(CONTROL, "u", CopyCommand::Go(Motion::HalfScreenUp)),
                held(CONTROL, "f", CopyCommand::Go(Motion::ScreenDown)),
                held(CONTROL, "b", CopyCommand::Go(Motion::ScreenUp)),
                // The chord that asks for a search on the terminal, which goes on doing so.
                held(CMD, "f", CopyCommand::Search(Direction::Up)),
            ]),
        }
    }
}

const CONTROL: Modifiers = Modifiers {
    control: true,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

impl CopyKeys {
    /// The command `input` completes together with the keys held in `typing`, or `None` for a key that asks for nothing yet.
    ///
    /// Shift is left out of the lookup, as the text a key types, such as `$` or `V`, tells of it already.
    /// A key that Option has type another character is looked up by the key of its `chord` as well.
    /// Escape leaves copy mode whatever is bound.
    pub fn command(
        &self,
        typing: &mut Typing,
        input: &KeyInput,
        chord: Option<Chord<'_>>,
    ) -> Option<CopyCommand> {
        let modifiers = Modifiers {
            shift: false,
            ..input.modifiers
        };
        let key = match &input.key {
            Key::Character(text) if modifiers == Modifiers::default() => {
                return match typing.press(&self.typed, text) {
                    Typed::Complete(command) => Some(command),
                    Typed::Begun | Typed::Unbound => None,
                };
            }
            // Pressed on the way to a capital, which may go on with what was typed.
            key if key.is_modifier() => return None,
            // Not in the table, so that no choice of keys can leave the user without a way out.
            Key::Escape => return Some(CopyCommand::Leave),
            Key::Character(text) => Some(text.as_str()),
            key => key.name(),
        };
        typing.cancel();
        let by_chord = chord.map(shifted);
        // Not by the chord alone, as only the text a key types tells of the symbols on it.
        let names = [key, by_chord.as_deref()].into_iter().flatten();
        self.pressed
            .action_of_first(names.map(|name| Chord::new(modifiers, name)))
    }
}

/// The key of `chord` as Shift makes it when held, as far as that goes without knowing the keyboard: for letters.
fn shifted(chord: Chord<'_>) -> String {
    if chord.modifiers.shift {
        chord.key.to_uppercase()
    } else {
        chord.key.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::strip_keys::ALT;

    fn typed(text: &str, modifiers: Modifiers) -> KeyInput {
        KeyInput {
            key: Key::Character(text.to_owned()),
            text: Some(text.to_owned()),
            modifiers,
        }
    }

    fn plain(text: &str) -> KeyInput {
        typed(text, Modifiers::default())
    }

    fn named(key: Key) -> KeyInput {
        KeyInput {
            key,
            text: None,
            modifiers: Modifiers::default(),
        }
    }

    /// What `inputs`, pressed one after another, ask for.
    fn commands(keys: &CopyKeys, inputs: &[KeyInput]) -> Vec<Option<CopyCommand>> {
        let mut typing = Typing::default();
        inputs
            .iter()
            .map(|input| keys.command(&mut typing, input, None))
            .collect()
    }

    #[test]
    fn a_key_is_looked_up_by_the_text_it_types_with_shift_held_or_not() {
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let select_rows = Some(CopyCommand::Select(SelectionKind::Rows));
        for modifiers in [Modifiers::default(), shift] {
            let asked = commands(&CopyKeys::default(), &[typed("V", modifiers)]);
            assert_eq!(asked, [select_rows], "{modifiers:?}");
        }
    }

    #[test]
    fn a_key_held_with_control_is_another_key() {
        let mut keys = CopyKeys::default();
        keys.typed.unbind("d");
        assert_eq!(commands(&keys, &[plain("d")]), [None]);
        assert_eq!(
            commands(&keys, &[typed("d", CONTROL)]),
            [Some(CopyCommand::Go(Motion::HalfScreenDown))]
        );
    }

    #[test]
    fn a_key_held_with_option_is_looked_up_by_what_it_types_with_option_and_without() {
        let shifted = Modifiers { shift: true, ..ALT };
        let mut keys = CopyKeys::default();
        for (key, command) in [
            ("j", CopyCommand::Go(Motion::Down)),
            ("J", CopyCommand::Go(Motion::LastRow)),
            ("$", CopyCommand::Go(Motion::RowEnd)),
        ] {
            keys.pressed.bind(Chord::new(ALT, key), command);
        }
        for (modifiers, key, types, motion) in [
            (ALT, "j", "∆", Motion::Down),
            (ALT, "j", "j", Motion::Down),
            (shifted, "j", "Ô", Motion::LastRow),
            (shifted, "4", "$", Motion::RowEnd),
        ] {
            let chord = Some(Chord::new(modifiers, key));
            let command = keys.command(&mut Typing::default(), &typed(types, modifiers), chord);
            assert_eq!(command, Some(CopyCommand::Go(motion)), "{key} {types}");
        }
    }

    #[test]
    fn a_key_unbound_by_what_it_types_with_option_asks_for_nothing_by_its_other_name() {
        let mut keys = CopyKeys::default();
        let w = Chord::new(ALT, "w");
        keys.pressed.bind(w, CopyCommand::Go(Motion::NextWord));
        keys.pressed.unbind(Chord::new(ALT, "∑"));
        let command = keys.command(&mut Typing::default(), &typed("∑", ALT), Some(w));
        assert_eq!(command, None);
    }

    #[test]
    fn a_key_that_types_no_text_is_looked_up_by_its_name() {
        let down = CopyCommand::Go(Motion::Down);
        let arrow = Chord::new(Modifiers::default(), "down");
        let mut keys = CopyKeys::default();
        assert_eq!(commands(&keys, &[named(Key::ArrowDown)]), [None]);
        keys.pressed.bind(arrow, down);
        assert_eq!(commands(&keys, &[named(Key::ArrowDown)]), [Some(down)]);
    }

    #[test]
    fn a_command_can_take_two_keys_with_shift_pressed_in_between() {
        let mut keys = CopyKeys::default();
        keys.typed.bind("gE", CopyCommand::Copy);
        let inputs = [plain("g"), named(Key::Shift), plain("E")];
        assert_eq!(
            commands(&keys, &inputs),
            [None, None, Some(CopyCommand::Copy)]
        );
    }

    #[test]
    fn a_chord_breaks_off_a_command_half_typed() {
        let mut keys = CopyKeys::default();
        keys.typed.bind("gE", CopyCommand::Copy);
        let inputs = [plain("g"), typed("z", CONTROL), plain("E")];
        assert_eq!(commands(&keys, &inputs), [None; 3]);
    }

    #[test]
    fn escape_leaves_even_with_nothing_bound() {
        let keys = CopyKeys {
            typed: Sequences::new(&[]),
            pressed: Bindings::new(&[]),
        };
        assert_eq!(
            commands(&keys, &[named(Key::Escape)]),
            [Some(CopyCommand::Leave)]
        );
    }
}
