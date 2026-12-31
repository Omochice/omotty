//! Whether a page has come through loading, as one that brings the app down does not.

use std::time::{Duration, Instant};

use crate::port::pages::Url;

/// How long the document of a page has to be at an address for the page to have settled there.
// Longer than loading takes, because a page may bring the app down by what it draws or runs only once it is there.
const SETTLES_AFTER: Duration = Duration::from_secs(10);

/// One stay of a page at an address, which ends when it goes elsewhere or is loaded again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stay {
    /// The address.
    pub url: Url,
    /// How often the page had begun to load by then.
    // Asked for beside the address, as a page loaded again may have its new document before anyone sees it wait for one.
    pub loads: u64,
}

/// How far a page has come with settling at its address.
///
/// The time is always handed in, as the app's rules read no clock.
#[derive(Debug, Default, PartialEq, Eq)]
pub enum Settling {
    /// It was not seen at any address yet, or waits for its document.
    #[default]
    Nowhere,
    /// It is at an address and settles there at a time.
    Arriving {
        /// Its stay there.
        stay: Stay,
        /// When it settles.
        until: Instant,
    },
    /// It settled at an address.
    Settled(Stay),
}

impl Settling {
    /// Notes that the page is on `stay` at the time `now`.
    pub fn follow(&mut self, stay: Stay, now: Instant) {
        match self {
            Self::Settled(last) if *last == stay => {}
            Self::Arriving { stay: last, until } if *last == stay => {
                if *until <= now {
                    *self = Self::Settled(stay);
                }
            }
            _ => {
                *self = Self::Arriving {
                    stay,
                    until: now + SETTLES_AFTER,
                }
            }
        }
    }

    /// Whether the page settled at `url`.
    pub fn is_settled_at(&self, url: &Url) -> bool {
        matches!(self, Self::Settled(stay) if stay.url == *url)
    }

    /// When the page settles if it stays where it is, or `None` when it has or is nowhere yet.
    pub fn until(&self) -> Option<Instant> {
        match self {
            Self::Arriving { until, .. } => Some(*until),
            Self::Nowhere | Self::Settled(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(address: &str) -> Url {
        Url::parse(address).unwrap()
    }

    fn stay(url: &Url) -> Stay {
        Stay {
            url: url.clone(),
            loads: 0,
        }
    }

    #[test]
    fn a_page_settles_once_it_has_been_at_its_address_for_ten_seconds() {
        let start = Instant::now();
        let here = url("https://a.test/");
        let mut settling = Settling::default();
        assert_eq!(settling.until(), None);
        settling.follow(stay(&here), start);
        assert_eq!(settling.until(), Some(start + SETTLES_AFTER));
        settling.follow(stay(&here), start + SETTLES_AFTER / 2);
        assert!(!settling.is_settled_at(&here));
        settling.follow(stay(&here), start + SETTLES_AFTER);
        assert!(settling.is_settled_at(&here));
        assert_eq!(settling.until(), None);
    }

    #[test]
    fn a_page_that_goes_elsewhere_has_to_settle_anew() {
        let start = Instant::now();
        let (here, there) = (url("https://a.test/"), url("https://b.test/"));
        let mut settling = Settling::Settled(stay(&here));
        settling.follow(stay(&there), start);
        assert!(!settling.is_settled_at(&here));
        assert!(!settling.is_settled_at(&there));
        settling.follow(stay(&here), start + SETTLES_AFTER);
        assert!(!settling.is_settled_at(&here));
        assert_eq!(settling.until(), Some(start + 2 * SETTLES_AFTER));
    }
}
