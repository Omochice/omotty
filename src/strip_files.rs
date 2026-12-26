//! The files the columns of the windows are kept in between starts.
//!
//! Every window has a file of its own, numbered from 0, beside a lock file of the same number that it holds for as long as it is open.
//! A file whose lock nobody holds was left behind, and the next window to start takes it over.

mod notation;

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use omotty_core::port::strip_store::{Recalled, SavedStrip, StripStore};

use crate::private_directory::make_private;
use crate::xdg;

/// Keeps the columns of this window in a file of its own.
#[derive(Default)]
pub struct StripFiles {
    directory: Option<PathBuf>,
    /// The file of this window, once it has one.
    own: Option<Claimed>,
    /// The files of windows that are gone, which this window has recalled as well.
    taken_over: Vec<Claimed>,
}

/// A numbered file no other window uses while this is held.
struct Claimed {
    path: PathBuf,
    /// Let go of by the system when the process ends in whatever way, which a lock file merely being there would not be.
    _lock: File,
}

impl StripFiles {
    /// Keeps the files where the XDG base directory specification has a program keep its state.
    pub fn new() -> Self {
        Self {
            directory: xdg::state(),
            ..Self::default()
        }
    }

    fn claim(&mut self) -> anyhow::Result<Recalled> {
        let directory = self.directory.as_deref().context("no home is known")?;
        make_private(directory).with_context(|| format!("prepare {}", directory.display()))?;
        let numbered = highest_number(directory)?.map_or(0, |highest| highest + 1);
        let mut recalled = Recalled::default();
        for number in 0.. {
            if number >= numbered && self.own.is_some() {
                break;
            }
            let path = directory.join(format!("{number}.json"));
            let Some(lock) = lock(&path.with_extension("lock"))? else {
                // Whatever is wrong with the file of another window is for that one to tell.
                if let Ok(Some(strip)) = read(&path) {
                    recalled.elsewhere.extend(strip.sessions());
                }
                continue;
            };
            let found = read(&path).unwrap_or_else(|err| {
                recalled.problems.push(set_aside(&path, &err));
                None
            });
            let left_behind = found.is_some();
            recalled.strips.extend(found);
            let claimed = Claimed { path, _lock: lock };
            if self.own.is_none() {
                self.own = Some(claimed);
            } else if left_behind {
                self.taken_over.push(claimed);
            }
        }
        Ok(recalled)
    }
}

impl StripStore for StripFiles {
    fn recall(&mut self) -> Recalled {
        self.claim().unwrap_or_else(|err| {
            // The files claimed until then hold columns nobody was given, which keeping others would destroy.
            self.own = None;
            self.taken_over.clear();
            Recalled {
                problems: vec![format!("the columns will not be remembered: {err:#}")],
                ..Recalled::default()
            }
        })
    }

    fn keep(&mut self, strip: &SavedStrip) -> Result<(), String> {
        // The user was told when no file could be had.
        let Some(own) = &self.own else {
            return Ok(());
        };
        write(&own.path, &notation::text(strip)).map_err(|err| {
            format!(
                "the columns could not be saved to {}: {err}",
                own.path.display()
            )
        })?;
        for taken_over in self.taken_over.drain(..) {
            // One that stays would only bring its columns back once more.
            let _ = fs::remove_file(&taken_over.path);
        }
        Ok(())
    }
}

/// The highest number a file in `directory` has.
fn highest_number(directory: &Path) -> io::Result<Option<u32>> {
    let mut highest = None;
    for entry in fs::read_dir(directory)? {
        let path = PathBuf::from(entry?.file_name());
        let numbered = path
            .extension()
            .is_some_and(|extension| extension == "json" || extension == "lock");
        let number = path
            .file_stem()
            .and_then(|stem| stem.to_str()?.parse().ok());
        if numbered {
            highest = highest.max(number);
        }
    }
    Ok(highest)
}

/// Locks the file at `path`, created when missing, or `None` when another process holds it.
fn lock(path: &Path) -> io::Result<Option<File>> {
    let file = for_the_user_alone().truncate(false).open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

fn for_the_user_alone() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create(true).mode(0o600);
    options
}

/// The strip kept at `path`, or `None` when there is no such file.
fn read(path: &Path) -> anyhow::Result<Option<SavedStrip>> {
    match fs::read_to_string(path) {
        Ok(text) => notation::strip(&text).map(Some),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// Moves the file at `path` out of the way of the columns to come, telling the user why.
fn set_aside(path: &Path, why: &anyhow::Error) -> String {
    let aside = path.with_extension("broken");
    let place = match fs::rename(path, &aside) {
        Ok(()) => &aside,
        Err(_) => path,
    };
    format!(
        "the columns kept in {} could not be read: {why:#}",
        place.display()
    )
}

/// Writes `text` to `path` so that whoever reads it finds either all of it or what was there before.
fn write(path: &Path, text: &str) -> io::Result<()> {
    let beside = path.with_extension("new");
    let mut file = for_the_user_alone().truncate(true).open(&beside)?;
    file.write_all(text.as_bytes())?;
    fs::rename(&beside, path)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use omotty_core::domain::strip::{Column, Share};
    use omotty_core::port::strip_store::{SavedPane, SavedTerminal};

    use super::*;

    /// A directory of its own under the temporary one, removed with everything in it at the end of the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("omotty-strips-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }

        /// A window starting, with what it recalls.
        fn window(&self) -> (StripFiles, Recalled) {
            let mut files = StripFiles {
                directory: Some(self.0.clone()),
                ..StripFiles::default()
            };
            let recalled = files.recall();
            (files, recalled)
        }

        /// The names of the files in it with the extension `extension`.
        fn files(&self, extension: &str) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .filter(|name| name.ends_with(extension))
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn strip(session: u128) -> SavedStrip {
        SavedStrip {
            columns: vec![Column {
                item: SavedPane::attached_to(session),
                share: Share::Half,
            }],
            focused: 0,
            closing: vec![SavedTerminal::of(session + 100)],
            ..SavedStrip::default()
        }
    }

    #[test]
    fn a_window_recalls_what_the_one_before_it_kept_last() {
        let scratch = Scratch::new("again");
        let (mut first, recalled) = scratch.window();
        assert_eq!(recalled.strips, []);
        assert_eq!(recalled.problems, Vec::<String>::new());
        first.keep(&strip(1)).unwrap();
        first.keep(&strip(2)).unwrap();
        drop(first);
        let (_, recalled) = scratch.window();
        assert_eq!(recalled.strips, [strip(2)]);
        assert_eq!(recalled.elsewhere, Vec::<u128>::new());
        assert_eq!(scratch.files("new"), Vec::<String>::new());
    }

    #[test]
    fn a_window_beside_an_open_one_leaves_its_columns_alone() {
        let scratch = Scratch::new("beside");
        let (mut first, _) = scratch.window();
        first.keep(&strip(1)).unwrap();
        let (mut second, recalled) = scratch.window();
        assert_eq!(recalled.strips, []);
        assert_eq!(recalled.elsewhere, [1, 101]);
        second.keep(&strip(2)).unwrap();
        assert_eq!(scratch.files("json"), ["0.json", "1.json"]);
    }

    #[test]
    fn a_window_takes_over_the_columns_of_every_window_that_is_gone() {
        let scratch = Scratch::new("over");
        let (mut first, _) = scratch.window();
        let (mut second, _) = scratch.window();
        first.keep(&strip(1)).unwrap();
        second.keep(&strip(2)).unwrap();
        drop((first, second));
        let (mut third, recalled) = scratch.window();
        assert_eq!(recalled.strips, [strip(1), strip(2)]);
        // Nothing is lost while it has not kept them itself, and nobody else recalls them meanwhile.
        assert_eq!(scratch.files("json"), ["0.json", "1.json"]);
        assert_eq!(scratch.window().1.strips, []);
        third.keep(&strip(3)).unwrap();
        assert_eq!(scratch.files("json"), ["0.json"]);
        drop(third);
        assert_eq!(scratch.window().1.strips, [strip(3)]);
    }

    #[test]
    fn a_window_that_starts_after_the_first_of_two_is_gone_recalls_that_one_alone() {
        let scratch = Scratch::new("first");
        let (mut first, _) = scratch.window();
        let (mut second, _) = scratch.window();
        first.keep(&strip(1)).unwrap();
        second.keep(&strip(2)).unwrap();
        drop(first);
        let (_, recalled) = scratch.window();
        assert_eq!(recalled.strips, [strip(1)]);
        assert_eq!(recalled.elsewhere, [2, 102]);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_set_aside_and_told_of() {
        let scratch = Scratch::new("broken");
        let (mut first, _) = scratch.window();
        first.keep(&strip(1)).unwrap();
        drop(first);
        fs::write(scratch.0.join("0.json"), "{\"version\": 1, \"colu").unwrap();
        let (mut second, recalled) = scratch.window();
        assert_eq!(recalled.strips, []);
        assert_eq!(recalled.problems.len(), 1);
        assert!(recalled.problems[0].contains("0.broken"), "{recalled:?}");
        assert_eq!(scratch.files("broken"), ["0.broken"]);
        second.keep(&strip(2)).unwrap();
        drop(second);
        assert_eq!(scratch.window().1.strips, [strip(2)]);
    }

    #[test]
    fn without_a_directory_nothing_is_recalled_or_kept_and_the_user_is_told_once() {
        let scratch = Scratch::new("file");
        fs::write(&scratch.0, "").unwrap();
        for directory in [None, Some(scratch.0.clone())] {
            let mut files = StripFiles {
                directory,
                ..StripFiles::default()
            };
            let recalled = files.recall();
            assert_eq!(recalled.strips, []);
            assert_eq!(recalled.problems.len(), 1, "{recalled:?}");
            assert_eq!(files.keep(&strip(1)), Ok(()));
        }
        let _ = fs::remove_file(&scratch.0);
    }

    #[test]
    fn a_window_that_cannot_take_over_every_file_leaves_them_all_as_they_were() {
        let scratch = Scratch::new("halfway");
        let (mut first, _) = scratch.window();
        first.keep(&strip(1)).unwrap();
        drop(first);
        let no_lock = scratch.0.join("1.lock");
        fs::create_dir(&no_lock).unwrap();
        let (mut second, recalled) = scratch.window();
        assert_eq!(recalled.strips, []);
        assert_eq!(recalled.problems.len(), 1, "{recalled:?}");
        assert_eq!(second.keep(&strip(2)), Ok(()));
        drop(second);
        fs::remove_dir(&no_lock).unwrap();
        assert_eq!(scratch.window().1.strips, [strip(1)]);
    }

    #[test]
    fn a_strip_that_cannot_be_written_is_an_error_that_leaves_what_was_kept() {
        let scratch = Scratch::new("refused");
        let (mut first, _) = scratch.window();
        first.keep(&strip(1)).unwrap();
        fs::create_dir(scratch.0.join("0.new")).unwrap();
        assert!(first.keep(&strip(2)).is_err());
        drop(first);
        assert_eq!(scratch.window().1.strips, [strip(1)]);
    }

    #[test]
    fn no_other_user_can_read_the_files() {
        let scratch = Scratch::new("private");
        let (mut first, _) = scratch.window();
        first.keep(&strip(1)).unwrap();
        for name in ["0.json", "0.lock"] {
            let mode = fs::metadata(scratch.0.join(name))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{name}");
        }
    }
}
