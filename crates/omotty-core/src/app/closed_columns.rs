//! The columns the user closed a moment ago, which can still be brought back.

use std::time::{Duration, Instant};

use crate::domain::pane_id::PaneId;
use crate::domain::strip::{Column, Share, Strip};

/// Where in the strip a column was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    index: usize,
    /// The pane before it, unless that was the dashboard or none.
    before: Option<PaneId>,
    /// How much of the viewport it took.
    pub share: Share,
}

impl Place {
    /// The place of the column at `index` of `strip`, whose panes `name` tells apart, or `None` when there is no such column.
    pub fn of<T>(
        index: usize,
        strip: &Strip<T>,
        name: impl Fn(&T) -> Option<PaneId>,
    ) -> Option<Self> {
        let (before, from) = strip.columns().split_at_checked(index)?;
        Some(Self::after(before, from.first()?.share, name))
    }

    /// The place right after `columns`, the first of a strip whose panes `name` tells apart, of a column that takes `share` of the viewport.
    pub fn after<T>(
        columns: &[Column<T>],
        share: Share,
        name: impl Fn(&T) -> Option<PaneId>,
    ) -> Self {
        Self {
            index: columns.len(),
            before: columns.last().and_then(|before| name(&before.item)),
            share,
        }
    }

    /// Where the column goes in `strip` as it is now.
    // Next to its old neighbour first, because the number of columns before the two may be another by now.
    pub fn index_in<T>(self, strip: &Strip<T>, name: impl Fn(&T) -> Option<PaneId>) -> usize {
        self.before
            .and_then(|before| strip.items().position(|item| name(item) == Some(before)))
            .map_or(self.index, |before| before + 1)
    }
}

/// One closed column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedColumn<T> {
    /// What is left of what it showed.
    pub content: T,
    /// Where it was.
    pub place: Place,
}

/// The closed columns that can be brought back, each until its time is up.
///
/// The time is always handed in, as the app's rules read no clock.
#[derive(Debug)]
pub struct ClosedColumns<T> {
    /// The latest last, each with when its time is up once it was told the time.
    columns: Vec<(ClosedColumn<T>, Option<Instant>)>,
}

// Not derived, which would ask for contents that have a default too.
impl<T> Default for ClosedColumns<T> {
    fn default() -> Self {
        Self {
            columns: Vec::new(),
        }
    }
}

impl<T> ClosedColumns<T> {
    /// Keeps `column`, whose time begins with the next [`Self::expire`].
    pub fn keep(&mut self, column: ClosedColumn<T>) {
        self.columns.push((column, None));
    }

    /// The column closed last, which is kept no longer.
    pub fn take_last(&mut self) -> Option<ClosedColumn<T>> {
        self.columns.pop().map(|(column, _)| column)
    }

    /// What is left of the column closed last among those whose content is `wanted`, which is kept no longer.
    pub fn take_where(&mut self, wanted: impl Fn(&T) -> bool) -> Option<T> {
        let index = self.contents().rposition(wanted)?;
        Some(self.columns.remove(index).0.content)
    }

    /// Begins the time of the columns kept since the last call, which is up `after` from `now`, and hands out those whose time is up.
    pub fn expire(&mut self, now: Instant, after: Duration) -> Vec<ClosedColumn<T>> {
        let mut over = Vec::new();
        for (column, until) in std::mem::take(&mut self.columns) {
            let until = until.unwrap_or(now + after);
            if until <= now {
                over.push(column);
            } else {
                self.columns.push((column, Some(until)));
            }
        }
        over
    }

    /// When the time of the next column is up.
    pub fn until(&self) -> Option<Instant> {
        self.columns.iter().filter_map(|&(_, until)| until).min()
    }

    /// What is left of the columns kept.
    pub fn contents(&self) -> impl DoubleEndedIterator<Item = &T> + ExactSizeIterator {
        self.columns.iter().map(|(column, _)| &column.content)
    }

    /// What is left of the columns kept, for changing it in place.
    pub fn contents_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.columns
            .iter_mut()
            .map(|(column, _)| &mut column.content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::pane_id::PaneIds;

    const SECOND: Duration = Duration::from_secs(1);

    fn closed(content: u8) -> ClosedColumn<u8> {
        ClosedColumn {
            content,
            place: Place {
                index: 0,
                before: None,
                share: Share::Half,
            },
        }
    }

    fn keeping(contents: &[u8]) -> ClosedColumns<u8> {
        let mut columns = ClosedColumns::default();
        for &content in contents {
            columns.keep(closed(content));
        }
        columns
    }

    #[test]
    fn the_column_closed_last_comes_first() {
        let mut columns = keeping(&[1, 2]);
        assert_eq!(columns.take_last(), Some(closed(2)));
        assert_eq!(columns.take_last(), Some(closed(1)));
        assert_eq!(columns.take_last(), None);
    }

    #[test]
    fn the_time_of_a_column_begins_when_it_is_told_the_time() {
        let start = Instant::now();
        let mut columns = keeping(&[1]);
        assert_eq!(columns.until(), None);
        assert_eq!(columns.expire(start, 2 * SECOND), []);
        assert_eq!(columns.until(), Some(start + 2 * SECOND));
        columns.keep(closed(2));
        assert_eq!(columns.expire(start + SECOND, 2 * SECOND), []);
        assert_eq!(columns.expire(start + 2 * SECOND, 2 * SECOND), [closed(1)]);
        assert_eq!(columns.until(), Some(start + 3 * SECOND));
        assert_eq!(columns.contents().collect::<Vec<_>>(), [&2]);
        assert_eq!(columns.expire(start + 3 * SECOND, 2 * SECOND), [closed(2)]);
        assert_eq!(columns.until(), None);
    }

    #[test]
    fn a_column_taken_from_among_the_others_leaves_them_their_time() {
        let start = Instant::now();
        let mut columns = keeping(&[1]);
        columns.expire(start, SECOND);
        columns.keep(closed(2));
        columns.expire(start + SECOND / 2, SECOND);
        assert_eq!(columns.take_where(|&content| content == 1), Some(1));
        assert_eq!(columns.take_where(|&content| content == 1), None);
        assert_eq!(columns.until(), Some(start + SECOND * 3 / 2));
        assert_eq!(columns.contents().collect::<Vec<_>>(), [&2]);
    }

    /// A strip of `len` columns, each showing its name.
    fn strip(len: usize) -> (Strip<Option<PaneId>>, PaneIds) {
        let mut ids = PaneIds::default();
        let mut strip = Strip::new(None);
        for _ in 1..len {
            strip.open(Some(ids.allocate()));
        }
        (strip, ids)
    }

    #[test]
    fn a_place_is_after_the_same_neighbour_wherever_that_is_by_now() {
        let (mut strip, mut ids) = strip(4);
        let place = Place::of(2, &strip, |pane| *pane).unwrap();
        strip.close(2);
        assert_eq!(place.index_in(&strip, |pane| *pane), 2);
        let opened = Column {
            item: Some(ids.allocate()),
            share: Share::Half,
        };
        strip.insert(1, opened);
        assert_eq!(place.index_in(&strip, |pane| *pane), 3);
    }

    #[test]
    fn a_place_whose_neighbour_is_gone_or_has_no_name_is_where_it_was_counted_from_the_start() {
        let (mut strip, _) = strip(4);
        let beside_the_dashboard = Place::of(1, &strip, |pane| *pane).unwrap();
        let last = Place::of(3, &strip, |pane| *pane).unwrap();
        strip.close(2);
        assert_eq!(last.index_in(&strip, |pane| *pane), 3);
        assert_eq!(beside_the_dashboard.index_in(&strip, |pane| *pane), 1);
        assert_eq!(Place::of(3, &strip, |pane| *pane), None);
    }
}
