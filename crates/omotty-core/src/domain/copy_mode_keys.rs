//! The keys that run copy mode, bound as Vim binds its own.

use crate::domain::action_name::NamedAction;
use crate::domain::bindings::Bindings;
use crate::domain::copy_mode::{Motion, SelectionKind};
use crate::domain::key_input::{Key, KeyInput};
use crate::domain::strip_keys::{Chord, Modifiers};

/// What a key asks of copy mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyCommand {
    /// Moves the cursor.
    Go(Motion),
    /// Starts, stops or changes the selection.
    Select(SelectionKind),
    /// Copies the selection and leaves.
    Copy,
    /// Leaves without copying.
    Leave,
}

impl NamedAction for CopyCommand {
    const NAMES: &'static [(&'static str, Self)] = &[
        ("left", Self::Go(Motion::Left)),
        ("down", Self::Go(Motion::Down)),
        ("up", Self::Go(Motion::Up)),
        ("right", Self::Go(Motion::Right)),
        ("row-start", Self::Go(Motion::RowStart)),
        ("row-end", Self::Go(Motion::RowEnd)),
        ("next-word", Self::Go(Motion::NextWord)),
        ("previous-word", Self::Go(Motion::PreviousWord)),
        ("word-end", Self::Go(Motion::WordEnd)),
        ("half-screen-down", Self::Go(Motion::HalfScreenDown)),
        ("half-screen-up", Self::Go(Motion::HalfScreenUp)),
        ("select-characters", Self::Select(SelectionKind::Characters)),
        ("select-rows", Self::Select(SelectionKind::Rows)),
        ("copy", Self::Copy),
        ("leave", Self::Leave),
    ];
}

/// The keys bound to copy-mode commands unless the user says otherwise, each named by the text it types.
pub fn copy_bindings() -> Bindings<CopyCommand> {
    let bound = |modifiers, key, command| (Chord { modifiers, key }, command);
    let typed = |key, command| bound(Modifiers::default(), key, command);
    Bindings::new(&[
        typed("h", CopyCommand::Go(Motion::Left)),
        typed("j", CopyCommand::Go(Motion::Down)),
        typed("k", CopyCommand::Go(Motion::Up)),
        typed("l", CopyCommand::Go(Motion::Right)),
        typed("0", CopyCommand::Go(Motion::RowStart)),
        typed("$", CopyCommand::Go(Motion::RowEnd)),
        typed("w", CopyCommand::Go(Motion::NextWord)),
        typed("b", CopyCommand::Go(Motion::PreviousWord)),
        typed("e", CopyCommand::Go(Motion::WordEnd)),
        // Vim takes these two with Control, and a page takes them bare, so both are bound.
        typed("d", CopyCommand::Go(Motion::HalfScreenDown)),
        typed("u", CopyCommand::Go(Motion::HalfScreenUp)),
        bound(CONTROL, "d", CopyCommand::Go(Motion::HalfScreenDown)),
        bound(CONTROL, "u", CopyCommand::Go(Motion::HalfScreenUp)),
        typed("v", CopyCommand::Select(SelectionKind::Characters)),
        typed("V", CopyCommand::Select(SelectionKind::Rows)),
        typed("y", CopyCommand::Copy),
        typed("q", CopyCommand::Leave),
    ])
}

const CONTROL: Modifiers = Modifiers {
    control: true,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

/// The command `input` stands for in copy mode by `bound`, or `None` for a key bound to nothing.
///
/// Shift is left out of the lookup, as the text a key types, such as `$` or `V`, tells of it already.
/// Escape leaves copy mode whatever is bound.
pub fn copy_command(bound: &Bindings<CopyCommand>, input: &KeyInput) -> Option<CopyCommand> {
    let key = match &input.key {
        // Not in the table, so that no choice of keys can leave the user without a way out.
        Key::Escape => return Some(CopyCommand::Leave),
        Key::Character(text) => text.as_str(),
        key => key.name()?,
    };
    let modifiers = Modifiers {
        shift: false,
        ..input.modifiers
    };
    bound.action(Chord { modifiers, key })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str, modifiers: Modifiers) -> KeyInput {
        KeyInput {
            key: Key::Character(text.to_owned()),
            text: Some(text.to_owned()),
            modifiers,
        }
    }

    #[test]
    fn a_key_is_looked_up_by_the_text_it_types_with_shift_held_or_not() {
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let select_rows = Some(CopyCommand::Select(SelectionKind::Rows));
        for modifiers in [Modifiers::default(), shift] {
            let asked = copy_command(&copy_bindings(), &typed("V", modifiers));
            assert_eq!(asked, select_rows, "{modifiers:?}");
        }
    }

    #[test]
    fn a_key_held_with_control_is_another_key() {
        let mut bound = copy_bindings();
        bound.unbind(Chord {
            modifiers: Modifiers::default(),
            key: "d",
        });
        assert_eq!(
            copy_command(&bound, &typed("d", Modifiers::default())),
            None
        );
        assert_eq!(
            copy_command(&bound, &typed("d", CONTROL)),
            Some(CopyCommand::Go(Motion::HalfScreenDown))
        );
    }

    #[test]
    fn a_key_that_types_no_text_is_looked_up_by_its_name() {
        let down = CopyCommand::Go(Motion::Down);
        let arrow = Chord {
            modifiers: Modifiers::default(),
            key: "down",
        };
        let input = KeyInput {
            key: Key::ArrowDown,
            text: None,
            modifiers: Modifiers::default(),
        };
        assert_eq!(copy_command(&copy_bindings(), &input), None);
        assert_eq!(
            copy_command(&Bindings::new(&[(arrow, down)]), &input),
            Some(down)
        );
    }

    #[test]
    fn escape_leaves_even_with_nothing_bound() {
        let escape = KeyInput {
            key: Key::Escape,
            text: None,
            modifiers: Modifiers::default(),
        };
        assert_eq!(
            copy_command(&Bindings::new(&[]), &escape),
            Some(CopyCommand::Leave)
        );
    }
}
