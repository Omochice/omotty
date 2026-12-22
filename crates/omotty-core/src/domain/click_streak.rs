//! Telling double and triple clicks from single ones.

use std::time::{Duration, Instant};

/// The longest a click may come after the one before and still go on from it.
const INTERVAL: Duration = Duration::from_millis(500);

/// The clicks made on one place in quick succession, where `P` tells places apart.
#[derive(Debug)]
pub struct ClickStreak<P> {
    last: Option<(P, Instant)>,
    count: u32,
}

impl<P> Default for ClickStreak<P> {
    fn default() -> Self {
        Self {
            last: None,
            count: 0,
        }
    }
}

impl<P: PartialEq> ClickStreak<P> {
    /// Notes a click on `place` and returns how many there were in a row by now, 2 for a double click.
    pub fn click(&mut self, place: P, now: Instant) -> u32 {
        let goes_on = self.last.as_ref().is_some_and(|(last, at)| {
            *last == place && now.saturating_duration_since(*at) <= INTERVAL
        });
        self.count = if goes_on { self.count + 1 } else { 1 };
        self.last = Some((place, now));
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_on_one_place_in_quick_succession_are_counted() {
        let mut streak = ClickStreak::default();
        let start = Instant::now();
        let counts: Vec<u32> = (0..3)
            .map(|index| streak.click("a", start + INTERVAL * index))
            .collect();
        assert_eq!(counts, [1, 2, 3]);
    }

    #[test]
    fn a_click_elsewhere_or_too_late_starts_over() {
        let mut streak = ClickStreak::default();
        let start = Instant::now();
        streak.click("a", start);
        assert_eq!(streak.click("b", start), 1);
        let late = start + INTERVAL + Duration::from_millis(1);
        assert_eq!(streak.click("b", late), 1);
        assert_eq!(streak.click("b", late), 2);
    }
}
