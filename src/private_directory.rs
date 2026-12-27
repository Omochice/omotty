//! Directories no other user can look into.

use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::Path;
use std::{fs, io};

const PRIVATE: u32 = 0o700;

/// Creates `directory` for the user alone, or takes it back from others when it exists.
///
/// # Errors
/// Fails when the directory cannot be created or belongs to someone else.
pub fn make_private(directory: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(PRIVATE)
        .create(directory)?;
    // Set as well as created with, because creating leaves a directory that already exists as it is.
    // This also fails for a directory the user does not own, where the first write to it would fail otherwise.
    fs::set_permissions(directory, fs::Permissions::from_mode(PRIVATE))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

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
