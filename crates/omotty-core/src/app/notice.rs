//! What the user is told over the window, and for how long.

use std::time::{Duration, Instant};

/// Long enough to read a few lines that nobody was waiting for.
const SHOWN_FOR: Duration = Duration::from_secs(8);

/// Lines shown over the window until their time is up or the user goes on.
///
/// The time is always handed in, as the app's rules read no clock.
#[derive(Debug, Default)]
pub struct Notice {
    shown: Option<Shown>,
    /// Lines from where no time is known, to be shown once it is.
    waiting: Vec<String>,
}

#[derive(Debug)]
struct Shown {
    text: String,
    until: Instant,
}

impl Notice {
    /// Shows `line` from `now` on, below the lines still shown, which then stay as long as it does.
    pub fn tell(&mut self, line: &str, now: Instant) {
        self.expire(now);
        self.show(line, now);
    }

    /// Has [`Self::keep_up`] show `line`, for telling the user of something where no time is known.
    pub fn tell_soon(&mut self, line: String) {
        self.waiting.push(line);
    }

    /// Shows the lines told since the last call from `now` on and takes away those whose time is up, telling whether that changed anything.
    pub fn keep_up(&mut self, now: Instant) -> bool {
        let expired = self.expire(now);
        let waiting = std::mem::take(&mut self.waiting);
        for line in &waiting {
            self.show(line, now);
        }
        expired || !waiting.is_empty()
    }

    fn show(&mut self, line: &str, now: Instant) {
        let until = now + SHOWN_FOR;
        match &mut self.shown {
            Some(shown) => {
                shown.text.push('\n');
                shown.text.push_str(line);
                shown.until = until;
            }
            none => {
                *none = Some(Shown {
                    text: line.to_owned(),
                    until,
                });
            }
        }
    }

    /// Takes the lines away, those not shown yet as well.
    pub fn clear(&mut self) {
        self.shown = None;
        self.waiting.clear();
    }

    fn expire(&mut self, now: Instant) -> bool {
        self.shown.take_if(|shown| shown.until <= now).is_some()
    }

    /// The lines shown, or `None` when there are none.
    pub fn text(&self) -> Option<&str> {
        self.shown.as_ref().map(|shown| shown.text.as_str())
    }

    /// When the time of the lines shown is up.
    pub fn until(&self) -> Option<Instant> {
        self.shown.as_ref().map(|shown| shown.until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn a_line_is_shown_until_its_time_is_up() {
        let start = Instant::now();
        let mut notice = Notice::default();
        notice.tell("it broke", start);
        let until = notice.until().unwrap();
        assert!(!notice.keep_up(until - SECOND));
        assert_eq!(notice.text(), Some("it broke"));
        assert!(notice.keep_up(until));
        assert_eq!(notice.text(), None);
        assert_eq!(notice.until(), None);
        assert!(!notice.keep_up(until));
    }

    #[test]
    fn a_further_line_joins_those_shown_and_keeps_them_as_long_as_itself() {
        let start = Instant::now();
        let mut notice = Notice::default();
        notice.tell("one", start);
        let first_until = notice.until().unwrap();
        notice.tell("two", start + SECOND);
        assert_eq!(notice.text(), Some("one\ntwo"));
        assert_eq!(notice.until(), Some(first_until + SECOND));
    }

    #[test]
    fn a_line_whose_time_is_up_is_not_joined() {
        let start = Instant::now();
        let mut notice = Notice::default();
        notice.tell("one", start);
        let until = notice.until().unwrap();
        notice.tell("two", until);
        assert_eq!(notice.text(), Some("two"));
    }

    #[test]
    fn a_line_told_without_the_time_is_shown_from_the_next_time_on() {
        let start = Instant::now();
        let mut notice = Notice::default();
        notice.tell("one", start);
        notice.tell_soon("two".to_owned());
        assert_eq!(notice.text(), Some("one"));
        assert!(notice.keep_up(start + SECOND));
        assert_eq!(notice.text(), Some("one\ntwo"));
        assert!(!notice.keep_up(start + SECOND));
    }

    #[test]
    fn clearing_takes_every_line_away() {
        let mut notice = Notice::default();
        notice.tell("one", Instant::now());
        notice.tell_soon("two".to_owned());
        notice.clear();
        assert!(!notice.keep_up(Instant::now()));
        assert_eq!(notice.text(), None);
    }
}
