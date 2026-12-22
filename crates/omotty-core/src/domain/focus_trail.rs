//! Which columns had the focus, for going back to them.

/// The columns that had the focus, each named by a `K`, the latest first.
#[derive(Debug)]
pub struct FocusTrail<K> {
    visited: Vec<K>,
}

impl<K> Default for FocusTrail<K> {
    fn default() -> Self {
        Self {
            visited: Vec::new(),
        }
    }
}

impl<K: PartialEq> FocusTrail<K> {
    /// Notes that `column` has the focus now, which changes nothing while it had it already.
    pub fn visit(&mut self, column: K) {
        if self.visited.first() == Some(&column) {
            return;
        }
        // Each column is kept once, so that the trail grows no longer than the strip.
        self.visited.retain(|visited| *visited != column);
        self.visited.insert(0, column);
    }

    /// Forgets the columns for which `open` says no.
    pub fn retain(&mut self, open: impl FnMut(&K) -> bool) {
        self.visited.retain(open);
    }

    /// The column that had the focus before the one that has it now.
    pub fn previous(&self) -> Option<&K> {
        self.visited.get(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trail(visited: &[u8]) -> FocusTrail<u8> {
        let mut trail = FocusTrail::default();
        for &column in visited {
            trail.visit(column);
        }
        trail
    }

    #[test]
    fn the_column_before_is_the_one_left_last() {
        assert_eq!(trail(&[]).previous(), None);
        assert_eq!(trail(&[1]).previous(), None);
        assert_eq!(trail(&[1, 2, 3]).previous(), Some(&2));
    }

    #[test]
    fn staying_on_a_column_leaves_the_one_before_it() {
        assert_eq!(trail(&[1, 2, 2]).previous(), Some(&1));
    }

    #[test]
    fn going_back_makes_the_column_left_the_one_before() {
        assert_eq!(trail(&[1, 2, 3, 2]).previous(), Some(&3));
    }

    #[test]
    fn a_column_that_closed_gives_way_to_the_one_before_it() {
        let mut trail = trail(&[1, 2, 3]);
        trail.retain(|&column| column != 2);
        assert_eq!(trail.previous(), Some(&1));
    }
}
