//! Directories no other user can look into.

use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::Path;
#[cfg(target_os = "macos")]
use std::process::{Command, Stdio};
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
    fs::set_permissions(directory, fs::Permissions::from_mode(PRIVATE))?;
    #[cfg(target_os = "macos")]
    remove_access_list(directory)?;
    Ok(())
}

/// Takes away the access control list of `directory`, which may allow others in whatever its mode says.
// Only on macOS, as elsewhere the mode also limits what such a list allows.
// By way of a program, because the standard library does not reach these lists and the calls of the system would take unsafe code.
#[cfg(target_os = "macos")]
fn remove_access_list(directory: &Path) -> io::Result<()> {
    let output = Command::new("/bin/chmod")
        .arg("-N")
        .arg(directory)
        .stdin(Stdio::null())
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    let told = String::from_utf8_lossy(&output.stderr);
    Err(io::Error::other(told.trim().to_owned()))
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

    #[cfg(target_os = "macos")]
    #[test]
    fn a_directory_does_not_keep_what_the_one_above_allows_others() {
        const FOR_ALL_BELOW: &str =
            "everyone allow list,search,read,file_inherit,directory_inherit";
        let run = |program: &str, options: &[&str], path: &Path| {
            let output = Command::new(program).args(options).arg(path).output();
            let output = output.unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        let access_list = |path: &Path| run("/bin/ls", &["-led"], path).lines().count() - 1;
        let scratch = Scratch::new("inherited");
        fs::create_dir_all(&scratch.0).unwrap();
        run("/bin/chmod", &["+a", FOR_ALL_BELOW], &scratch.0);
        let there_before = scratch.0.join("drafts");
        fs::create_dir(&there_before).unwrap();
        assert_eq!(access_list(&there_before), 1);
        for directory in [there_before, scratch.0.join("pages")] {
            make_private(&directory).unwrap();
            assert_eq!(access_list(&directory), 0, "{}", directory.display());
        }
    }

    #[test]
    fn a_directory_that_cannot_be_created_is_an_error() {
        let scratch = Scratch::new("blocked");
        fs::write(&scratch.0, "a file where the directory should be").unwrap();
        assert!(make_private(&scratch.0.join("pages")).is_err());
        fs::remove_file(&scratch.0).unwrap();
    }
}
