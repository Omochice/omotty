//! The files that text taken from pages is edited in.
//!
//! Each is alone in a directory of its own, because editors leave files of their own beside the one they edit, which hold the text as well.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Context as _;
use omotty_core::domain::shell_word::shell_word;
use omotty_core::port::editor::{Draft, Editor};
use omotty_core::port::terminals::Command;

use crate::private_directory::make_private;
use crate::xdg;

/// Opens text in the user's editor by way of a file for each.
pub struct DraftFiles {
    directory: Option<PathBuf>,
    shell: String,
    /// The editor as the shell is to be told of it.
    editor: String,
}

impl DraftFiles {
    /// Has the drafts opened with `editor`, a command for the user's shell, or with the one the environment names when that is `None`.
    pub fn new(editor: Option<String>) -> Self {
        Self {
            directory: xdg::state().map(|state| state.join("drafts")),
            shell: named_by("SHELL").unwrap_or_else(|| "/bin/sh".to_owned()),
            editor: editor
                .or_else(|| named_by("VISUAL"))
                .or_else(|| named_by("EDITOR"))
                .unwrap_or_else(|| "vim".to_owned()),
        }
    }

    fn write(&self, text: &str) -> anyhow::Result<PathBuf> {
        let drafts = self.directory.as_deref().context("no home is known")?;
        make_private(drafts).with_context(|| format!("prepare {}", drafts.display()))?;
        let directory = new_directory(drafts)
            .with_context(|| format!("create a directory in {}", drafts.display()))?;
        let path = directory.join("field.txt");
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        let written = options
            .open(&path)
            .and_then(|mut file| file.write_all(text.as_bytes()));
        if written.is_err() {
            // Not left to the caller, who gets no draft to discard.
            let _ = fs::remove_dir_all(&directory);
        }
        written.with_context(|| format!("write {}", path.display()))?;
        Ok(path)
    }
}

/// What the environment `variable` holds, unless it is nothing.
fn named_by(variable: &str) -> Option<String> {
    std::env::var(variable)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// Creates a directory in `parent` of a name no other had before, not even one that is gone.
// The lowest number that is free would be simpler, but an editor that is killed can leave a swap file elsewhere under the path of the draft, and offers the text in it when a draft has that path again.
fn new_directory(parent: &Path) -> io::Result<PathBuf> {
    loop {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        // The process is named as well, because the clock can be set back between two windows.
        let name = format!("{}-{}", now.as_nanos(), std::process::id());
        let directory = parent.join(name);
        match DirBuilder::new().mode(0o700).create(&directory) {
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            created => return created.map(|()| directory),
        }
    }
}

impl Editor for DraftFiles {
    fn begin(&mut self, text: &str) -> Result<Draft, String> {
        let path = self.write(text).map_err(|err| format!("{err:#}"))?;
        // Through a login shell, because an app started from the Finder has none of what the user adds to `PATH`.
        let args = [
            "-l".to_owned(),
            "-c".to_owned(),
            format!("{} {}", self.editor, shell_word(&path.to_string_lossy())),
        ];
        Ok(Draft {
            path,
            command: Command {
                program: self.shell.clone(),
                args: args.into(),
            },
        })
    }

    fn read(&self, draft: &Draft) -> Result<String, String> {
        fs::read_to_string(&draft.path).map_err(|err| {
            format!(
                "the text could not be read from {}: {err}",
                draft.path.display()
            )
        })
    }

    fn discard(&mut self, draft: Draft) {
        if let Some(directory) = draft.path.parent() {
            // One that stays is in nobody's way.
            let _ = fs::remove_dir_all(directory);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    /// Drafts of its own under the temporary directory, removed at the end of the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("omotty-drafts-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }

        fn files(&self, editor: &str) -> DraftFiles {
            DraftFiles {
                directory: Some(self.0.clone()),
                shell: "/bin/sh".to_owned(),
                editor: editor.to_owned(),
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_the_command_makes_of_the_text_is_read_back() {
        let scratch = Scratch::new("it's here");
        let mut files = scratch.files("printf ' new' >>");
        let draft = files.begin("old").unwrap();
        assert_eq!(files.read(&draft).unwrap(), "old");
        let ended = std::process::Command::new(&draft.command.program)
            .args(&draft.command.args)
            .status()
            .unwrap();
        assert!(ended.success());
        assert_eq!(files.read(&draft).unwrap(), "old new");
    }

    #[test]
    fn a_draft_is_for_the_user_alone() {
        let scratch = Scratch::new("private");
        let draft = scratch.files("vim").begin("secret").unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&draft.path), 0o600);
        assert_eq!(mode(draft.path.parent().unwrap()), 0o700);
    }

    #[test]
    fn a_discarded_draft_goes_with_what_lies_beside_it_and_leaves_the_others() {
        let scratch = Scratch::new("discard");
        let mut files = scratch.files("vim");
        let (one, other) = (files.begin("one").unwrap(), files.begin("other").unwrap());
        fs::write(one.path.with_extension("txt~"), "one").unwrap();
        let directory = one.path.parent().unwrap().to_owned();
        files.discard(one.clone());
        assert!(!directory.exists());
        assert!(files.read(&one).unwrap_err().contains("field.txt"));
        assert_eq!(files.read(&other).unwrap(), "other");
    }

    #[test]
    fn no_draft_gets_the_path_another_one_had() {
        let scratch = Scratch::new("again");
        let mut files = scratch.files("vim");
        let one = files.begin("one").unwrap();
        let path = one.path.clone();
        files.discard(one);
        assert_ne!(files.begin("other").unwrap().path, path);
    }

    #[test]
    fn a_draft_that_cannot_be_written_leaves_nothing_behind() {
        // The file is the only part of the path that goes over this limit, as nothing else makes only the write fail.
        const PATH_MAX: usize = if cfg!(target_os = "macos") {
            1024
        } else {
            4096
        };
        let mut scratch = Scratch::new("unwritten");
        fs::create_dir_all(&scratch.0).unwrap();
        // Without the links in it, whose targets would count as well.
        scratch.0 = scratch.0.canonicalize().unwrap();
        let mut files = scratch.files("vim");
        let begun = files.begin("old").unwrap();
        let directory = begun.path.parent().unwrap().file_name().unwrap().len();
        files.discard(begun);
        let mut drafts = scratch.0.clone();
        let length = PATH_MAX - directory - 5;
        while drafts.as_os_str().len() < length {
            let missing = length - drafts.as_os_str().len() - 1;
            let part = if missing > 200 { 100 } else { missing };
            drafts.push("d".repeat(part));
        }
        files.directory = Some(drafts.clone());
        let problem = files.begin("old").unwrap_err();
        assert!(problem.contains("field.txt"), "{problem}");
        assert_eq!(fs::read_dir(&drafts).unwrap().count(), 0);
    }

    #[test]
    fn without_a_place_for_it_no_text_is_edited() {
        let mut files = DraftFiles {
            directory: None,
            ..Scratch::new("nowhere").files("vim")
        };
        assert_eq!(files.begin("old").unwrap_err(), "no home is known");
    }
}
