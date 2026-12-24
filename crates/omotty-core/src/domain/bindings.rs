//! Which chord asks for which action.

use crate::domain::strip_keys::{Chord, Modifiers};

/// The chords bound to the actions `A`, at most one action to a chord.
// A table rather than a match on the chord, so that the bindings can be changed while omotty runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bindings<A> {
    bound: Vec<(Modifiers, String, A)>,
}

impl<A: Copy> Bindings<A> {
    /// The bindings in `table`.
    pub fn new(table: &[(Chord<'_>, A)]) -> Self {
        let mut bindings = Self { bound: Vec::new() };
        for &(chord, action) in table {
            bindings.bind(chord, action);
        }
        bindings
    }

    /// Has `chord` ask for `action`, instead of what it asked for before.
    pub fn bind(&mut self, chord: Chord<'_>, action: A) {
        self.unbind(chord);
        self.bound
            .push((chord.modifiers, chord.key.to_owned(), action));
    }

    /// Has `chord` ask for nothing.
    pub fn unbind(&mut self, chord: Chord<'_>) {
        self.bound.retain(|(modifiers, key, _)| {
            (*modifiers, key.as_str()) != (chord.modifiers, chord.key)
        });
    }

    /// What `chord` asks for, if it is bound.
    pub fn action(&self, chord: Chord<'_>) -> Option<A> {
        self.bound
            .iter()
            .find(|(modifiers, key, _)| (*modifiers, key.as_str()) == (chord.modifiers, chord.key))
            .map(|&(_, _, action)| action)
    }

    /// Every chord that asks for something.
    #[cfg(test)]
    pub(crate) fn chords(&self) -> impl Iterator<Item = Chord<'_>> {
        self.bound.iter().map(|(modifiers, key, _)| Chord {
            modifiers: *modifiers,
            key,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::strip_keys::ALT;

    const ALT_H: Chord<'static> = Chord {
        modifiers: ALT,
        key: "h",
    };

    const PLAIN_H: Chord<'static> = Chord {
        modifiers: Modifiers { alt: false, ..ALT },
        key: "h",
    };

    #[test]
    fn a_chord_asks_for_what_it_is_bound_to() {
        let bindings = Bindings::new(&[(ALT_H, 1)]);
        assert_eq!(bindings.action(ALT_H), Some(1));
    }

    #[test]
    fn a_chord_with_other_modifiers_or_another_key_asks_for_nothing() {
        let bindings = Bindings::new(&[(ALT_H, 1)]);
        assert_eq!(bindings.action(PLAIN_H), None);
        assert_eq!(bindings.action(Chord { key: "l", ..ALT_H }), None);
    }

    #[test]
    fn binding_a_chord_again_replaces_what_it_asked_for() {
        let mut bindings = Bindings::new(&[(ALT_H, 1)]);
        bindings.bind(ALT_H, 2);
        assert_eq!(bindings.action(ALT_H), Some(2));
        bindings.unbind(ALT_H);
        assert_eq!(bindings.action(ALT_H), None);
    }
}
