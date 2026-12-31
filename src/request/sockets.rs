//! Where the sockets of the running windows are, which programs find without being told.

use std::fs::{self, DirBuilder, File, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use anyhow::Context as _;

/// How many windows can listen at a time.
const MOST: usize = 8;

/// The user the process runs as.
pub fn own_uid() -> u32 {
    rustix::process::geteuid().as_raw()
}

/// The directory the sockets of the user's windows are in.
// Under `/tmp` by the user's id rather than under `TMPDIR`, because `nix develop` and others change that, and a terminal outlives the window it was opened from.
pub fn directory() -> PathBuf {
    PathBuf::from(format!("/tmp/omotty.{}", own_uid()))
}

/// Where a window may be listening under `directory`, the likeliest first.
pub fn places(directory: &Path) -> impl Iterator<Item = PathBuf> {
    // The names are few and given out again, so that a single window is always found at the same place.
    (0..MOST).map(move |number| directory.join(format!("{number}.sock")))
}

/// Whether connecting to a place failed with `err` because no window listens there.
pub fn nobody_listens(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
    )
}

/// The file of a window's socket, removed when this is dropped.
pub struct SocketFile(PathBuf);

impl Drop for SocketFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Listens at the first place under `directory` where no window does, in place of what an earlier window may have left there.
///
/// # Errors
/// Fails when `directory` cannot be made the user's alone, or when every place is taken.
pub fn listen(directory: &Path) -> anyhow::Result<(UnixListener, SocketFile)> {
    make_private(directory, own_uid())
        .with_context(|| format!("prepare {}", directory.display()))?;
    // Held until the socket is there, so that two windows starting at once do not take the same place.
    // The directory itself is locked, because the daily cleaning of `/tmp` removes a lock file but no directory with a socket in it.
    let lock = File::open(directory)?;
    lock.lock()?;
    // A place counts as taken when it is merely out of reach, such as with too many files open, as a window may well listen there.
    let taken = |place: &Path| !UnixStream::connect(place).is_err_and(|err| nobody_listens(&err));
    let path = first_free(directory, taken).context("too many windows or files are open")?;
    match fs::remove_file(&path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err.into()),
        _ => {}
    }
    let listener =
        UnixListener::bind(&path).with_context(|| format!("listen on {}", path.display()))?;
    let file = SocketFile(path);
    fs::set_permissions(&file.0, Permissions::from_mode(0o600))?;
    Ok((listener, file))
}

fn first_free(directory: &Path, taken: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    places(directory).find(|place| !taken(place))
}

/// Creates `directory` for the user `uid` alone, or closes it to others when it exists.
///
/// # Errors
/// Fails when something else is there or when it belongs to someone else, who could then read what programs ask for or answer in the window's place.
fn make_private(directory: &Path, uid: u32) -> anyhow::Result<()> {
    match DirBuilder::new().mode(0o700).create(directory) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err.into()),
        _ => {}
    }
    // Asked without following a link, which another user could have put there as everyone may write to `/tmp`.
    let found = fs::symlink_metadata(directory)?;
    anyhow::ensure!(found.is_dir(), "it is not a directory");
    anyhow::ensure!(found.uid() == uid, "it belongs to another user");
    fs::set_permissions(directory, Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// A path of its own under the temporary directory, removed with everything in it at the end of the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("omotty-sockets-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
            let _ = fs::remove_file(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_missing_directory_is_created_for_the_user_alone() {
        let scratch = Scratch::new("missing");
        make_private(&scratch.0, own_uid()).unwrap();
        assert_eq!(mode(&scratch.0), 0o700);
    }

    #[test]
    fn a_directory_others_could_enter_is_closed_to_them() {
        let scratch = Scratch::new("open");
        fs::create_dir(&scratch.0).unwrap();
        fs::set_permissions(&scratch.0, Permissions::from_mode(0o755)).unwrap();
        make_private(&scratch.0, own_uid()).unwrap();
        assert_eq!(mode(&scratch.0), 0o700);
    }

    #[test]
    fn a_directory_of_another_user_is_not_used() {
        let scratch = Scratch::new("foreign");
        fs::create_dir(&scratch.0).unwrap();
        assert!(make_private(&scratch.0, own_uid() + 1).is_err());
    }

    #[test]
    fn a_link_to_a_directory_is_not_followed() {
        let target = Scratch::new("target");
        fs::create_dir(&target.0).unwrap();
        fs::set_permissions(&target.0, Permissions::from_mode(0o755)).unwrap();
        let link = Scratch::new("link");
        std::os::unix::fs::symlink(&target.0, &link.0).unwrap();
        assert!(make_private(&link.0, own_uid()).is_err());
        assert_eq!(mode(&target.0), 0o755);
    }

    #[test]
    fn a_window_takes_the_first_place_no_other_listens_on() {
        let directory = Path::new("/run");
        let free = |taken: &[&str]| {
            first_free(directory, |place| taken.iter().any(|t| place.ends_with(t)))
        };
        assert_eq!(free(&[]), Some(PathBuf::from("/run/0.sock")));
        assert_eq!(free(&["0.sock"]), Some(PathBuf::from("/run/1.sock")));
        assert_eq!(free(&["1.sock"]), Some(PathBuf::from("/run/0.sock")));
        assert_eq!(first_free(directory, |_| true), None);
    }

    #[test]
    fn a_place_that_may_be_in_use_is_left_alone() {
        let scratch = Scratch::new("unclear");
        fs::create_dir(&scratch.0).unwrap();
        // Connecting to a file fails with neither of the errors that say that nobody listens.
        let unclear = scratch.0.join("0.sock");
        fs::write(&unclear, "").unwrap();
        let (_listener, socket) = listen(&scratch.0).unwrap();
        assert_eq!(socket.0, scratch.0.join("1.sock"));
        assert!(unclear.metadata().unwrap().is_file());
    }

    #[test]
    fn a_socket_left_behind_is_replaced() {
        let scratch = Scratch::new("stale");
        fs::create_dir(&scratch.0).unwrap();
        let stale = scratch.0.join("0.sock");
        drop(UnixListener::bind(&stale).unwrap());
        // A program that another test is just starting holds the socket as well, until it runs.
        let give_up = Instant::now() + Duration::from_secs(10);
        loop {
            match UnixStream::connect(&stale) {
                Ok(_) => assert!(Instant::now() < give_up, "somebody still listens"),
                Err(err) if nobody_listens(&err) => break,
                Err(err) => panic!("nobody can tell whether somebody listens: {err}"),
            }
            std::thread::yield_now();
        }
        let (_listener, socket) = listen(&scratch.0).unwrap();
        assert_eq!(socket.0, stale);
    }
}
