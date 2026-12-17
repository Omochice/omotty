//! The hosts that pages are kept from loading anything from.

/// Whether `host` serves advertisements or follows readers from site to site, as one of the listed hosts or a name under one.
pub fn is_ad_host(host: &str) -> bool {
    HOSTS
        .iter()
        .any(|listed| is_or_is_under(host.as_bytes(), listed.as_bytes()))
}

// Compiled in rather than read from a filter list, so that nothing has to be fetched or parsed before the first page loads.
// The price is that only the largest advertising and tracking networks are covered.
const HOSTS: &[&str] = &[
    "adnxs.com",
    "adsrvr.org",
    "amazon-adsystem.com",
    "criteo.com",
    "criteo.net",
    "doubleclick.net",
    "google-analytics.com",
    "googleadservices.com",
    "googlesyndication.com",
    "googletagmanager.com",
    "googletagservices.com",
    "hotjar.com",
    "moatads.com",
    "openx.net",
    "outbrain.com",
    "pubmatic.com",
    "quantserve.com",
    "rubiconproject.com",
    "scorecardresearch.com",
    "taboola.com",
];

// Compared as bytes, because a host may hold characters wider than a byte and a string could not be cut at any length.
fn is_or_is_under(host: &[u8], listed: &[u8]) -> bool {
    let Some(above) = host.len().checked_sub(listed.len()) else {
        return false;
    };
    host[above..].eq_ignore_ascii_case(listed) && (above == 0 || host[above - 1] == b'.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listed_host_is_an_ad_host() {
        assert!(is_ad_host("doubleclick.net"));
    }

    #[test]
    fn a_name_under_a_listed_host_is_an_ad_host() {
        assert!(is_ad_host("securepubads.g.doubleclick.net"));
        assert!(is_ad_host("www.google-analytics.com"));
    }

    #[test]
    fn a_host_that_only_ends_like_a_listed_one_is_not() {
        assert!(!is_ad_host("notdoubleclick.net"));
        assert!(!is_ad_host("doubleclick.net.example.org"));
    }

    #[test]
    fn letter_case_does_not_matter() {
        assert!(is_ad_host("Stats.G.DoubleClick.NET"));
    }

    #[test]
    fn an_unlisted_host_is_not_an_ad_host() {
        assert!(!is_ad_host("example.org"));
        assert!(!is_ad_host("google.com"));
        assert!(!is_ad_host(""));
    }

    #[test]
    fn a_host_in_another_script_is_not_an_ad_host() {
        assert!(!is_ad_host("ああああああああ"));
    }
}
