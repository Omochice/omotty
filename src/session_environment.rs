//! What the programs in terminals find in their environment because omotty started them.

use std::ffi::OsStr;
use std::path::Path;

/// The command programs open an address with.
const BROWSER: &str = "BROWSER";

/// What the file of every omotty is called.
const OMOTTY: &str = env!("CARGO_PKG_NAME");

/// The variables terminals start with on top of omotty's own environment.
pub fn added() -> Vec<(String, String)> {
    let omotty = std::env::current_exe()
        .inspect_err(|err| eprintln!("omotty: programs cannot open pages by themselves: {err}"))
        .ok();
    browser(std::env::var_os(BROWSER).as_deref(), omotty.as_deref())
        .into_iter()
        .collect()
}

/// Has programs open addresses with the binary at `omotty`, unless the user has `chosen` something else.
// The bare path rather than `omotty open`, because many programs run the value as the name of one program instead of splitting it into words.
fn browser(chosen: Option<&OsStr>, omotty: Option<&Path>) -> Option<(String, String)> {
    if chosen.is_some_and(|chosen| !chosen.is_empty() && !is_omotty(chosen)) {
        return None;
    }
    Some((BROWSER.to_owned(), omotty?.to_str()?.to_owned()))
}

/// Whether `browser` is a copy of omotty, which another window left in the environment this one was started from.
///
/// A list of browsers, which has colons between them, is not, as omotty never leaves one.
fn is_omotty(browser: &OsStr) -> bool {
    let is_list = browser.as_encoded_bytes().contains(&b':');
    !is_list && Path::new(browser).file_name() == Some(OsStr::new(OMOTTY))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browser_for(chosen: Option<&str>) -> Option<(String, String)> {
        browser(chosen.map(OsStr::new), Some(Path::new("/bin/omotty")))
    }

    #[test]
    fn programs_open_addresses_with_omotty() {
        let omotty = Some(("BROWSER".to_owned(), "/bin/omotty".to_owned()));
        assert_eq!(browser_for(None), omotty);
        assert_eq!(browser_for(Some("")), omotty);
    }

    #[test]
    fn a_browser_the_user_chose_is_left_alone() {
        assert_eq!(browser_for(Some("firefox")), None);
        assert_eq!(browser_for(Some("/bin/omotty-picker")), None);
        assert_eq!(browser_for(Some("firefox:/old/bin/omotty")), None);
    }

    #[test]
    fn another_omotty_is_not_the_choice_of_the_user() {
        assert_eq!(
            browser_for(Some("/old/target/debug/omotty")),
            Some(("BROWSER".to_owned(), "/bin/omotty".to_owned()))
        );
    }

    #[test]
    fn without_a_known_path_nothing_is_added() {
        assert_eq!(browser(None, None), None);
    }
}
