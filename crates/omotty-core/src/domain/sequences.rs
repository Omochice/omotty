//! Which keys, typed one after another, ask for which action.

/// The sequences of typed keys bound to the actions `A`, at most one action to a sequence.
///
/// A sequence is written as the text its keys type, such as `"gg"` or `"G"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sequences<A> {
    bound: Vec<(String, A)>,
}

/// What the keys typed so far come to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed<A> {
    /// They ask for an action.
    Complete(A),
    /// They begin a longer sequence.
    Begun,
    /// No sequence starts this way.
    Unbound,
}

impl<A: Copy> Sequences<A> {
    /// The sequences in `table`.
    pub fn new(table: &[(&str, A)]) -> Self {
        let mut sequences = Self { bound: Vec::new() };
        for &(keys, action) in table {
            sequences.bind(keys, action);
        }
        sequences
    }

    /// Has `keys` ask for `action`, instead of what they asked for before.
    ///
    /// Longer sequences that begin with `keys` can no longer be typed.
    pub fn bind(&mut self, keys: &str, action: A) {
        self.unbind(keys);
        self.bound.push((keys.to_owned(), action));
    }

    /// Has `keys` ask for nothing.
    pub fn unbind(&mut self, keys: &str) {
        self.bound.retain(|(bound, _)| bound != keys);
    }

    /// What `typed` comes to.
    pub fn typed(&self, typed: &str) -> Typed<A> {
        if let Some(&(_, action)) = self.bound.iter().find(|(keys, _)| keys == typed) {
            return Typed::Complete(action);
        }
        if self.bound.iter().any(|(keys, _)| keys.starts_with(typed)) {
            return Typed::Begun;
        }
        Typed::Unbound
    }

    /// Every action some sequence asks for.
    #[cfg(test)]
    pub(crate) fn actions(&self) -> impl Iterator<Item = A> {
        self.bound.iter().map(|&(_, action)| action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_keys_complete_a_sequence_begin_one_or_lead_nowhere() {
        let sequences = Sequences::new(&[("j", 1), ("gg", 2)]);
        assert_eq!(sequences.typed("j"), Typed::Complete(1));
        assert_eq!(sequences.typed("g"), Typed::Begun);
        assert_eq!(sequences.typed("gg"), Typed::Complete(2));
        assert_eq!(sequences.typed("gj"), Typed::Unbound);
    }

    #[test]
    fn binding_a_sequence_again_replaces_what_it_asked_for() {
        let mut sequences = Sequences::new(&[("j", 1)]);
        sequences.bind("j", 2);
        assert_eq!(sequences.typed("j"), Typed::Complete(2));
        sequences.unbind("j");
        assert_eq!(sequences.typed("j"), Typed::Unbound);
    }

    #[test]
    fn a_sequence_is_no_longer_begun_once_all_that_start_with_it_are_unbound() {
        let mut sequences = Sequences::new(&[("gg", 1), ("gx", 2)]);
        sequences.unbind("gg");
        assert_eq!(sequences.typed("g"), Typed::Begun);
        sequences.unbind("gx");
        assert_eq!(sequences.typed("g"), Typed::Unbound);
    }
}
