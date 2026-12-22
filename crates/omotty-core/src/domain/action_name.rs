//! The names a settings file calls actions by.

/// An action the user can name.
pub trait NamedAction: Copy + 'static {
    /// Every action with its name.
    const NAMES: &'static [(&'static str, Self)];

    /// The action called `name`.
    fn named(name: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find(|(known, _)| *known == name)
            .map(|&(_, action)| action)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fmt::Debug;

    use super::*;
    use crate::domain::settings::Keys;

    /// Checks that each of `bound` has a name, and that no name stands for two actions.
    fn check<A: NamedAction + PartialEq + Debug>(bound: impl Iterator<Item = A>) {
        for action in bound {
            assert!(
                A::NAMES.iter().any(|&(_, named)| named == action),
                "{action:?} has no name"
            );
        }
        let names: HashSet<_> = A::NAMES.iter().map(|(name, _)| name).collect();
        assert_eq!(names.len(), A::NAMES.len());
    }

    #[test]
    fn every_action_with_a_key_has_a_name_of_its_own() {
        let keys = Keys::default();
        check(keys.strip.actions());
        check(keys.terminal.actions());
        check(keys.page.actions());
        check(keys.copy_mode.actions());
    }
}
