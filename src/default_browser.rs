//! The machine's default browser, reached through the command the desktop opens things with.

use std::process::{Command, Stdio};
use std::thread;

use omotty_core::port::default_browser::DefaultBrowser;
use omotty_core::port::pages::Url;

const OPEN: &str = if cfg!(target_os = "macos") {
    "/usr/bin/open"
} else {
    "xdg-open"
};

/// The default browser of the user's desktop.
pub struct SystemBrowser;

impl DefaultBrowser for SystemBrowser {
    fn open(&self, url: &Url) {
        if !is_web(url) {
            return;
        }
        let url = url.as_str().to_owned();
        // On a thread of its own rather than spawned and forgotten, because a child nobody waits for stays behind as a zombie.
        thread::spawn(
            move || match Command::new(OPEN).arg(url).stdin(Stdio::null()).status() {
                Ok(status) if status.success() => {}
                Ok(status) => eprintln!("omotty: open the default browser: {OPEN}: {status}"),
                Err(err) => eprintln!("omotty: open the default browser: {OPEN}: {err}"),
            },
        );
    }
}

/// Whether `url` is one a browser shows.
// A page can be at an address of its own choosing, and for other schemes the command would open a local file or start whichever application claims them.
fn is_web(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_leave_the_app() {
        for (address, web) in [
            ("https://example.test/a?b=c", true),
            ("http://localhost:8000/", true),
            ("file:///Applications/Calculator.app", false),
            ("data:text/html,hello", false),
            ("about:blank", false),
            ("ssh://example.test/", false),
        ] {
            assert_eq!(is_web(&Url::parse(address).unwrap()), web, "{address}");
        }
    }
}
