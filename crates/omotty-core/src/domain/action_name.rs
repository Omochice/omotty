//! The names a settings file calls actions by.

/// An action the user can name.
pub trait NamedAction: Copy + 'static {
    /// Every action with its name.
    const NAMES: &'static [(&'static str, Self)];

    /// The name of the action.
    fn name(self) -> &'static str;

    /// The action called `name`.
    fn named(name: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find(|(known, _)| *known == name)
            .map(|&(_, action)| action)
    }
}

/// Implements [`NamedAction`] for an enum from one list of its actions and their names, which does not compile while an action is missing.
// A macro rather than a list alone, as only a `match` has the compiler ask for the name of a new action, and one written beside the list could name what the list leaves out.
macro_rules! name_actions {
    ($actions:ty { $($variant:ident $(($($of:tt)+))? => $name:literal),+ $(,)? }) => {
        impl $crate::domain::action_name::NamedAction for $actions {
            const NAMES: &'static [(&'static str, Self)] =
                &[$(($name, Self::$variant $(($($of)+))?)),+];

            fn name(self) -> &'static str {
                match self {
                    $(Self::$variant $(($($of)+))? => $name),+
                }
            }
        }
    };
}
pub(crate) use name_actions;

#[cfg(test)]
mod tests {
    use std::fmt::Debug;

    use super::*;
    use crate::domain::copy_mode_keys::CopyCommand;
    use crate::domain::page_keys::PageCommand;
    use crate::domain::strip_keys::StripAction;
    use crate::domain::terminal_keys::TerminalAction;

    fn check<A: NamedAction + PartialEq + Debug>() {
        for &(_, action) in A::NAMES {
            assert_eq!(A::named(action.name()), Some(action));
        }
    }

    #[test]
    fn every_action_is_found_by_its_name() {
        check::<StripAction>();
        check::<TerminalAction>();
        check::<PageCommand>();
        check::<CopyCommand>();
    }

    #[test]
    fn an_unknown_name_stands_for_no_action() {
        assert_eq!(StripAction::named("explode"), None);
    }
}
