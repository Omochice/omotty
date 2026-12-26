//! Whether a page has come through loading, as one that brings the app down does not.

use std::time::{Duration, Instant};

use crate::port::pages::Url;

/// How long the document of a page has to be at an address for the page to have settled there.
// Longer than loading takes, because a page may bring the app down by what it draws or runs only once it is there.
const SETTLES_AFTER: Duration = Duration::from_secs(10);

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
        /// The address.
        url: Url,
        /// When it settles.
        until: Instant,
    },
    /// It settled at an address.
    Settled(Url),
}

impl Settling {
    /// Notes that the page is at `url` at the time `now`.
    pub fn follow(&mut self, url: Url, now: Instant) {
        match self {
            Self::Settled(at) if *at == url => {}
            Self::Arriving { url: at, until } if *at == url => {
                if *until <= now {
                    *self = Self::Settled(url);
                }
            }
            _ => {
                *self = Self::Arriving {
                    url,
                    until: now + SETTLES_AFTER,
                }
            }
        }
    }

    /// Whether the page settled at `url`.
    pub fn is_settled_at(&self, url: &Url) -> bool {
        matches!(self, Self::Settled(at) if at == url)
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

    #[test]
    fn a_page_settles_once_it_has_been_at_its_address_for_ten_seconds() {
        let start = Instant::now();
        let here = url("https://a.test/");
        let mut settling = Settling::default();
        assert_eq!(settling.until(), None);
        settling.follow(here.clone(), start);
        assert_eq!(settling.until(), Some(start + SETTLES_AFTER));
        settling.follow(here.clone(), start + SETTLES_AFTER / 2);
        assert!(!settling.is_settled_at(&here));
        settling.follow(here.clone(), start + SETTLES_AFTER);
        assert!(settling.is_settled_at(&here));
        assert_eq!(settling.until(), None);
    }

    #[test]
    fn a_page_that_goes_elsewhere_has_to_settle_anew() {
        let start = Instant::now();
        let (here, there) = (url("https://a.test/"), url("https://b.test/"));
        let mut settling = Settling::Settled(here.clone());
        settling.follow(there.clone(), start);
        assert!(!settling.is_settled_at(&here));
        assert!(!settling.is_settled_at(&there));
        settling.follow(here.clone(), start + SETTLES_AFTER);
        assert!(!settling.is_settled_at(&here));
        assert_eq!(settling.until(), Some(start + 2 * SETTLES_AFTER));
    }
}
