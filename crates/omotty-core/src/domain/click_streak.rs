//! Telling double and triple clicks from single ones.

use std::time::{Duration, Instant};

use crate::domain::geometry::Point;

/// The longest a click may come after the one before and still go on from it.
const INTERVAL: Duration = Duration::from_millis(500);

/// The most clicks in a row that mean something together, after which the next one starts over.
const MOST: u32 = 3;

/// A click on something, which a `T` names.
#[derive(Debug, Clone, Copy)]
pub struct Click<T> {
    /// What it was on.
    pub on: T,
    /// Where in the window it was, or the first of those in a row with it, in device pixels.
    pub at: Point,
    /// How far from there the next click has to stay to count as made at the same place, in pixels.
    pub reach: f64,
    /// When it was made.
    pub when: Instant,
    /// How many there were in a row by then, 2 for a double click.
    pub count: u32,
}

impl<T> Click<T> {
    /// Whether a click at `at` is made at the same place of the window.
    // By the place in the window rather than by what is there, as the first click may have had that scroll away from under the pointer.
    pub fn is_near(&self, at: Point) -> bool {
        self.at.distance(at) < self.reach
    }
}

/// The clicks made in quick succession.
#[derive(Debug)]
pub struct ClickStreak<T> {
    last: Option<Click<T>>,
}

impl<T> Default for ClickStreak<T> {
    fn default() -> Self {
        Self { last: None }
    }
}

impl<T> ClickStreak<T> {
    /// The click that one made now goes on from, provided that it is on the same thing.
    pub fn before(&self, now: Instant) -> Option<&Click<T>> {
        self.last.as_ref().filter(|last| {
            last.count < MOST && now.saturating_duration_since(last.when) <= INTERVAL
        })
    }

    /// Notes `click` for the next one to go on from.
    pub fn note(&mut self, click: Click<T>) {
        self.last = Some(click);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many clicks in a row those are that were made at each `x` in turn, so many milliseconds after the first one.
    fn counts(clicks: &[(f64, u64)]) -> Vec<u32> {
        let mut streak = ClickStreak::default();
        let start = Instant::now();
        let count = |&(x, after): &(f64, u64)| {
            let at = Point { x, y: 0.0 };
            let when = start + Duration::from_millis(after);
            let before = streak.before(when).filter(|last| last.is_near(at));
            let count = before.map_or(1, |last| last.count + 1);
            streak.note(Click {
                on: (),
                at,
                reach: 5.0,
                when,
                count,
            });
            count
        };
        clicks.iter().map(count).collect()
    }

    #[test]
    fn clicks_near_one_place_in_quick_succession_are_counted_up_to_three() {
        let clicks = [(0.0, 0), (4.0, 500), (1.0, 1000), (0.0, 1100), (0.0, 1200)];
        assert_eq!(counts(&clicks), [1, 2, 3, 1, 2]);
    }

    #[test]
    fn a_click_elsewhere_or_too_late_starts_over() {
        assert_eq!(counts(&[(0.0, 0), (5.0, 1), (5.0, 502)]), [1, 1, 1]);
    }
}
