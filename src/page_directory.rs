//! Where on this machine the pages keep what they remember between starts.

use std::ffi::OsString;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::{fs, io};

use anyhow::Context as _;

/// The user alone, because the cookies in the directory log whoever reads them in as the user.
const PRIVATE: u32 = 0o700;

/// The directory pages keep their logins and storage in, created when missing and closed to other users.
///
/// # Errors
/// Fails when no home directory is known, or when the directory cannot be created or belongs to someone else.
pub fn prepare() -> anyhow::Result<PathBuf> {
    let directory = location(std::env::var_os("XDG_DATA_HOME"), std::env::home_dir())
        .context("find the home directory")?;
    make_private(&directory).with_context(|| format!("prepare {}", directory.display()))?;
    Ok(directory)
}

fn location(data_home: Option<OsString>, home: Option<PathBuf>) -> Option<PathBuf> {
    let data_home = data_home
        .map(PathBuf::from)
        // The XDG base directory specification has a relative path ignored.
        .filter(|path| path.is_absolute())
        .or_else(|| Some(home?.join(".local/share")))?;
    Some(data_home.join("omotty/pages"))
}

/// Creates `directory` for the user alone, or takes it back from others when it exists.
fn make_private(directory: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(PRIVATE)
        .create(directory)?;
    // Set as well as created with, because creating leaves a directory that already exists as it is.
    // This also fails for a directory the user does not own, where Servo would panic on its first write.
    fs::set_permissions(directory, fs::Permissions::from_mode(PRIVATE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(data_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
        location(data_home.map(OsString::from), home.map(PathBuf::from))
    }

    /// A path of its own under the temporary directory, removed with everything in it at the end of the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("omotty-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn the_directory_is_under_the_data_home() {
        assert_eq!(
            at(Some("/data"), Some("/home/me")),
            Some(PathBuf::from("/data/omotty/pages"))
        );
    }

    #[test]
    fn without_a_usable_data_home_the_directory_is_under_the_home() {
        for data_home in [None, Some(""), Some("relative")] {
            assert_eq!(
                at(data_home, Some("/home/me")),
                Some(PathBuf::from("/home/me/.local/share/omotty/pages")),
                "{data_home:?}"
            );
        }
    }

    #[test]
    fn without_any_home_there_is_no_directory() {
        assert_eq!(at(None, None), None);
    }

    #[test]
    fn a_missing_directory_is_created_for_the_user_alone() {
        let scratch = Scratch::new("missing");
        let directory = scratch.0.join("omotty/pages");
        make_private(&directory).unwrap();
        assert_eq!(mode(&directory), 0o700);
    }

    #[test]
    fn a_directory_others_could_read_is_closed_to_them() {
        let scratch = Scratch::new("open");
        fs::create_dir_all(&scratch.0).unwrap();
        fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o755)).unwrap();
        make_private(&scratch.0).unwrap();
        assert_eq!(mode(&scratch.0), 0o700);
    }

    #[test]
    fn a_directory_that_cannot_be_created_is_an_error() {
        let scratch = Scratch::new("blocked");
        fs::write(&scratch.0, "a file where the directory should be").unwrap();
        assert!(make_private(&scratch.0.join("pages")).is_err());
        fs::remove_file(&scratch.0).unwrap();
    }
}
