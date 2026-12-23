use std::path::{Path, PathBuf};

use percent_encoding::percent_decode_str;
use url::Url;

/// The OSC 7 cwd one session reported most recently.
#[derive(Debug)]
pub struct CwdChange {
    /// The session that reported it.
    pub session: u128,
    /// The reported URL, usually `file://host/path`.
    pub cwd: Option<String>,
}

/// The machine the app runs on, against which a reported directory is shortened.
#[derive(Debug, Clone)]
pub struct Locality {
    /// The user's home directory, shown as `~`.
    pub home: Option<PathBuf>,
    /// The hostname a directory on this machine is reported with.
    pub host: String,
}

/// Where the cwd a shell reported is.
enum Place {
    Here(PathBuf),
    Elsewhere { host: String, path: String },
}

fn locate(cwd: &str, here: &Locality) -> Option<Place> {
    let url = Url::parse(cwd).ok().filter(|url| url.scheme() == "file")?;
    // Decoded by hand rather than with `Url::to_file_path`, which refuses a URL naming another host.
    let path = percent_decode_str(url.path())
        .decode_utf8_lossy()
        .into_owned();
    Some(match url.host_str() {
        Some(host)
            if !host.is_empty() && host != "localhost" && !same_machine(host, &here.host) =>
        {
            Place::Elsewhere {
                host: host.to_owned(),
                path,
            }
        }
        _ => Place::Here(PathBuf::from(path)),
    })
}

/// Whether two hostnames name one machine, whatever domain follows the name in each.
// The domain is left out of it, because macOS gives itself another with every network it joins and a shell goes on reporting the one it started with.
fn same_machine(one: &str, other: &str) -> bool {
    let name = |host: &str| host.split('.').next().unwrap_or_default().to_owned();
    name(one).eq_ignore_ascii_case(&name(other))
}

/// Turns the cwd a shell reported with OSC 7 into the text shown for it.
///
/// Returns `None` when `cwd` is not a `file://` URL.
pub fn label(cwd: &str, here: &Locality) -> Option<String> {
    Some(match locate(cwd, here)? {
        Place::Elsewhere { host, path } => format!("{host}:{path}"),
        Place::Here(path) => under_home(&path, here.home.as_deref()),
    })
}

/// The directory on this machine that the cwd a shell reported with OSC 7 names.
///
/// Returns `None` when `cwd` is not a `file://` URL or names another host.
pub fn local_path(cwd: &str, here: &Locality) -> Option<PathBuf> {
    match locate(cwd, here)? {
        Place::Here(path) => Some(path),
        Place::Elsewhere { .. } => None,
    }
}

fn under_home(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here() -> Locality {
        Locality {
            home: Some(PathBuf::from("/Users/chii")),
            host: "chii-mac".to_owned(),
        }
    }

    #[test]
    fn a_file_url_gives_its_path() {
        assert_eq!(
            label("file://chii-mac/opt/src", &here()).as_deref(),
            Some("/opt/src")
        );
    }

    #[test]
    fn a_path_under_home_starts_with_a_tilde() {
        assert_eq!(
            label("file://chii-mac/Users/chii/ghq/felis", &here()).as_deref(),
            Some("~/ghq/felis")
        );
        assert_eq!(
            label("file://chii-mac/Users/chiikawa", &here()).as_deref(),
            Some("/Users/chiikawa")
        );
    }

    #[test]
    fn home_itself_is_a_tilde() {
        assert_eq!(
            label("file://chii-mac/Users/chii", &here()).as_deref(),
            Some("~")
        );
        assert_eq!(
            label("file://chii-mac/Users/chii/", &here()).as_deref(),
            Some("~")
        );
    }

    #[test]
    fn percent_encoded_bytes_are_decoded() {
        assert_eq!(
            label("file://chii-mac/opt/my%20notes/%E3%81%A1%E3%81%83", &here()).as_deref(),
            Some("/opt/my notes/ちぃ")
        );
    }

    #[test]
    fn another_host_is_shown_before_the_path() {
        assert_eq!(
            label("file://build-box/home/chii/src", &here()).as_deref(),
            Some("build-box:/home/chii/src")
        );
        assert_eq!(
            label("file://build-box/Users/chii/src", &here()).as_deref(),
            Some("build-box:/Users/chii/src")
        );
    }

    #[test]
    fn an_empty_host_or_localhost_is_this_machine() {
        assert_eq!(
            label("file:///Users/chii/src", &here()).as_deref(),
            Some("~/src")
        );
        assert_eq!(
            label("file://localhost/Users/chii/src", &here()).as_deref(),
            Some("~/src")
        );
        assert_eq!(
            label("file://CHII-MAC/Users/chii/src", &here()).as_deref(),
            Some("~/src")
        );
    }

    #[test]
    fn a_cwd_that_is_not_a_file_url_gives_nothing() {
        assert_eq!(label("/Users/chii/src", &here()), None);
        assert_eq!(label("https://chii-mac/Users/chii", &here()), None);
    }

    #[test]
    fn a_directory_on_this_machine_gives_its_whole_path() {
        assert_eq!(
            local_path("file://chii-mac/Users/chii/my%20notes", &here()),
            Some(PathBuf::from("/Users/chii/my notes"))
        );
    }

    #[test]
    fn a_host_named_with_or_without_its_domain_is_the_same_machine() {
        let directory = Some(PathBuf::from("/opt"));
        for (reported, own) in [
            ("chii-mac.local", "chii-mac"),
            ("chii-mac", "chii-mac.local"),
            ("CHII-MAC.lan", "chii-mac.local"),
        ] {
            let here = Locality {
                home: None,
                host: own.to_owned(),
            };
            let cwd = format!("file://{reported}/opt");
            assert_eq!(local_path(&cwd, &here), directory, "{reported} on {own}");
        }
        assert_eq!(local_path("file://chii/opt", &here()), None);
    }

    #[test]
    fn a_directory_on_another_host_is_no_path_on_this_machine() {
        assert_eq!(local_path("file://build-box/home/chii/src", &here()), None);
    }

    #[test]
    fn a_cwd_that_is_not_a_file_url_is_no_path() {
        assert_eq!(local_path("/Users/chii/src", &here()), None);
    }
}
