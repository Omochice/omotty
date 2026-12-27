//! Where the XDG base directory specification has a program keep its files.

use std::ffi::OsString;
use std::path::PathBuf;

/// The base directory `variable` names, or `fallback` under `home` when it names none.
///
/// Returns `None` when neither is known.
pub fn base(variable: Option<OsString>, home: Option<PathBuf>, fallback: &str) -> Option<PathBuf> {
    variable
        .map(PathBuf::from)
        // The specification has a relative path ignored.
        .filter(|path| path.is_absolute())
        .or_else(|| Some(home?.join(fallback)))
}

/// The directory omotty keeps what it has under way in, or `None` when no home is known.
pub fn state() -> Option<PathBuf> {
    let base = base(
        std::env::var_os("XDG_STATE_HOME"),
        std::env::home_dir(),
        ".local/state",
    )?;
    Some(base.join("omotty"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(variable: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
        base(
            variable.map(OsString::from),
            home.map(PathBuf::from),
            ".local/share",
        )
    }

    #[test]
    fn the_base_is_where_the_variable_says() {
        assert_eq!(
            at(Some("/data"), Some("/home/me")),
            Some(PathBuf::from("/data"))
        );
    }

    #[test]
    fn without_a_usable_variable_the_base_is_under_the_home() {
        for variable in [None, Some(""), Some("relative")] {
            assert_eq!(
                at(variable, Some("/home/me")),
                Some(PathBuf::from("/home/me/.local/share")),
                "{variable:?}"
            );
        }
    }

    #[test]
    fn without_any_home_there_is_no_base() {
        assert_eq!(at(None, None), None);
    }
}
