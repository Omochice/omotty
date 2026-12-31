//! Which chord asks for which action.

use crate::domain::strip_keys::{Chord, Modifiers};

/// The chords bound to the actions `A`, at most one action to a chord.
// A table rather than a match on the chord, so that the bindings can be changed while omotty runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bindings<A> {
    /// The chords in the order they were bound, where one that asks for nothing was given back.
    bound: Vec<(Modifiers, String, Option<A>)>,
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
        self.set(chord, Some(action));
    }

    /// Has `chord` ask for nothing.
    // It stays in the table, as the press may answer to another chord as well, which would go on asking for what it is bound to.
    pub fn unbind(&mut self, chord: Chord<'_>) {
        self.set(chord, None);
    }

    fn set(&mut self, chord: Chord<'_>, action: Option<A>) {
        self.bound.retain(|(modifiers, key, _)| {
            (*modifiers, key.as_str()) != (chord.modifiers, chord.key)
        });
        self.bound
            .push((chord.modifiers, chord.key.to_owned(), action));
    }

    /// What `chord` asks for, if it is bound by its key or by the text that types with Shift.
    ///
    /// Of several bindings it answers to, the one made last counts.
    // Going by the text first or by the key first would each let a chord bound from the start hide one the user chose.
    pub fn action(&self, chord: Chord<'_>) -> Option<A> {
        self.action_of_first([chord])
    }

    /// What the first of `chords` asks for that was ever bound or unbound, where all of them are names of one press.
    pub fn action_of_first<'a>(&self, chords: impl IntoIterator<Item = Chord<'a>>) -> Option<A> {
        let entry = |chord| {
            self.bound
                .iter()
                .rfind(|(modifiers, key, _)| answers_to(chord, *modifiers, key))
        };
        chords
            .into_iter()
            .find_map(entry)
            .and_then(|&(_, _, action)| action)
    }

    /// Every chord that asks for something.
    #[cfg(test)]
    pub(crate) fn chords(&self) -> impl Iterator<Item = Chord<'_>> {
        self.bound
            .iter()
            .filter(|(_, _, action)| action.is_some())
            .map(|(modifiers, key, _)| Chord::new(*modifiers, key))
    }
}

/// Whether pressing `chord` is a press of `key` with `modifiers`, where Shift may go unnamed beside a text that is only typed with it.
fn answers_to(chord: Chord<'_>, modifiers: Modifiers, key: &str) -> bool {
    let by_key = (modifiers, key) == (chord.modifiers, chord.key);
    let held = Modifiers {
        shift: true,
        ..modifiers
    };
    by_key || (chord.shifted == Some(key) && held == chord.modifiers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::strip_keys::ALT;

    const ALT_H: Chord<'static> = Chord::new(ALT, "h");

    const PLAIN_H: Chord<'static> = Chord::new(Modifiers { alt: false, ..ALT }, "h");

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
