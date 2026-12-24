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
    /// Where in the window it was, in device pixels.
    pub at: Point,
    /// How far from there the pointer has to be to have been moved on purpose, in pixels.
    pub tremble: f64,
    /// When it was made.
    pub when: Instant,
    /// How many there were in a row by then, 2 for a double click.
    pub count: u32,
}

/// The clicks made at one place of the window in quick succession.
// By the place in the window rather than by what is there, as the first click may have had that scroll away from under the pointer.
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
    /// The click that one made at `at` goes on from, if it does.
    pub fn before(&self, at: Point, now: Instant) -> Option<&Click<T>> {
        self.last.as_ref().filter(|last| {
            last.count < MOST
                && last.at.distance(at) < last.tremble
                && now.saturating_duration_since(last.when) <= INTERVAL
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
            let count = streak.before(at, when).map_or(1, |last| last.count + 1);
            streak.note(Click {
                on: (),
                at,
                tremble: 5.0,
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
