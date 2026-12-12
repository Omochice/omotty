//! Names for columns that exist before felis has assigned their sessions an id.

/// Names one column of the strip for as long as it exists.
///
/// Session events carry it because the daemon's session id arrives only after the session is created, and an event may come before that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PaneId(u64);

/// Hands out a [`PaneId`] no earlier column was given.
#[derive(Debug, Default)]
pub struct PaneIds {
    next: u64,
}

impl PaneIds {
    /// A fresh id, distinct from every one handed out before.
    pub fn allocate(&mut self) -> PaneId {
        let id = PaneId(self.next);
        self.next += 1;
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_allocated_id_is_distinct() {
        let mut ids = PaneIds::default();
        let first = ids.allocate();
        let second = ids.allocate();
        let third = ids.allocate();
        assert_ne!(first, second);
        assert_ne!(second, third);
        assert_ne!(first, third);
    }
}
