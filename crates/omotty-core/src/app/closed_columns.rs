//! The columns the user closed a moment ago, which can still be brought back.

use std::time::{Duration, Instant};

use crate::domain::pane_id::PaneId;
use crate::domain::strip::{Strip, Width};
use crate::port::pages::Url;
use crate::port::terminals::Command;

/// What a closed column showed, as far as it takes to show it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// A terminal, whose session goes on without it.
    Terminal {
        /// The session it showed.
        session: u128,
        /// The command it ran in place of a shell.
        command: Option<Command>,
    },
    /// The page at an address.
    Page(Url),
}

/// Where in the strip a column was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    index: usize,
    /// The pane left of it, unless that was the dashboard or none.
    left: Option<PaneId>,
    /// How wide it was.
    pub width: Width,
}

impl Place {
    /// The place of the column at `index` of `strip`, whose panes `name` tells apart, or `None` when there is no such column.
    pub fn of<T>(
        index: usize,
        strip: &Strip<T>,
        name: impl Fn(&T) -> Option<PaneId>,
    ) -> Option<Self> {
        let columns = strip.columns();
        Some(Self {
            index,
            left: index
                .checked_sub(1)
                .and_then(|left| name(&columns[left].item)),
            width: columns.get(index)?.width,
        })
    }

    /// Where the column goes in `strip` as it is now.
    // Beside its old neighbour first, because the number of columns left of the two may be another by now.
    pub fn index_in<T>(self, strip: &Strip<T>, name: impl Fn(&T) -> Option<PaneId>) -> usize {
        self.left
            .and_then(|left| strip.items().position(|item| name(item) == Some(left)))
            .map_or(self.index, |left| left + 1)
    }
}

/// One closed column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedColumn {
    /// What it showed.
    pub content: Content,
    /// Where it was.
    pub place: Place,
}

/// The closed columns that can be brought back, each until its time is up.
///
/// The time is always handed in, as the app's rules read no clock.
#[derive(Debug, Default)]
pub struct ClosedColumns {
    /// The latest last, each with when its time is up once it was told the time.
    columns: Vec<(ClosedColumn, Option<Instant>)>,
}

impl ClosedColumns {
    /// Keeps `column`, whose time begins with the next [`Self::expire`].
    pub fn keep(&mut self, column: ClosedColumn) {
        self.columns.push((column, None));
    }

    /// The column closed last, which is kept no longer.
    pub fn take_last(&mut self) -> Option<ClosedColumn> {
        self.columns.pop().map(|(column, _)| column)
    }

    /// Begins the time of the columns kept since the last call, which is up `after` from `now`, and hands out those whose time is up.
    pub fn expire(&mut self, now: Instant, after: Duration) -> Vec<ClosedColumn> {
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

    /// The sessions of the columns kept.
    pub fn sessions(&self) -> impl Iterator<Item = u128> {
        self.columns
            .iter()
            .filter_map(|(column, _)| match column.content {
                Content::Terminal { session, .. } => Some(session),
                Content::Page(_) => None,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::pane_id::PaneIds;
    use crate::domain::strip::Column;

    const SECOND: Duration = Duration::from_secs(1);

    fn closed(session: u128) -> ClosedColumn {
        ClosedColumn {
            content: Content::Terminal {
                session,
                command: None,
            },
            place: Place {
                index: 0,
                left: None,
                width: Width::Half,
            },
        }
    }

    fn keeping(sessions: &[u128]) -> ClosedColumns {
        let mut columns = ClosedColumns::default();
        for &session in sessions {
            columns.keep(closed(session));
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
        assert_eq!(columns.sessions().collect::<Vec<_>>(), [2]);
        assert_eq!(columns.expire(start + 3 * SECOND, 2 * SECOND), [closed(2)]);
        assert_eq!(columns.until(), None);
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
    fn a_place_is_right_of_the_same_neighbour_wherever_that_is_by_now() {
        let (mut strip, mut ids) = strip(4);
        let place = Place::of(2, &strip, |pane| *pane).unwrap();
        strip.close(2);
        assert_eq!(place.index_in(&strip, |pane| *pane), 2);
        let opened = Column {
            item: Some(ids.allocate()),
            width: Width::Half,
        };
        strip.insert(1, opened);
        assert_eq!(place.index_in(&strip, |pane| *pane), 3);
    }

    #[test]
    fn a_place_whose_neighbour_is_gone_or_has_no_name_is_where_it_was_counted_from_the_left() {
        let (mut strip, _) = strip(4);
        let beside_the_dashboard = Place::of(1, &strip, |pane| *pane).unwrap();
        let last = Place::of(3, &strip, |pane| *pane).unwrap();
        strip.close(2);
        assert_eq!(last.index_in(&strip, |pane| *pane), 3);
        assert_eq!(beside_the_dashboard.index_in(&strip, |pane| *pane), 1);
        assert_eq!(Place::of(3, &strip, |pane| *pane), None);
    }
}
