//! Editing the text of a page's field in the user's editor, in a terminal over the columns.

use std::fmt;
use std::path::PathBuf;

use super::StripApp;
use crate::app::drop_down::Slot;
use crate::app::pane::Pane;
use crate::domain::pane_id::PaneId;
use crate::port::clipboard::Clipboard;
use crate::port::editor::Draft;
use crate::port::pages::{Page as _, Pages};
use crate::port::terminals::{Start, Terminals};

/// A text that is being edited.
pub(super) struct Edit {
    /// The page it was taken from and is to go back to.
    page: PaneId,
    draft: Draft,
    before: String,
}

/// A text that a page was given and has not answered for.
pub(super) struct Written {
    page: PaneId,
    draft: Draft,
    text: String,
}

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Asks the focused page for the text of its field, or brings up the editor that has a text already.
    pub(super) fn edit_field(&mut self) {
        // Not asked while there is an editor, as the page takes the field it was asked for last as the one a text goes back to.
        if self.workspace.drop_down_mut().bring_up(Slot::Editor) {
            return;
        }
        if let Some(Pane::Page { view, .. }) = self.workspace.focused() {
            view.read_field();
        }
    }

    /// Opens the editor on `text`, which `page` said its focused field holds, or brings up the one that is open already.
    pub(super) fn field_read(&mut self, page: PaneId, text: Option<String>)
    where
        T::Error: fmt::Display,
    {
        // The user may have gone elsewhere since the page was asked.
        if self.workspace.focused().and_then(Pane::id) != Some(page) {
            return;
        }
        // One text at a time, as the first would otherwise be left without a way back to it.
        if !self.workspace.drop_down_mut().bring_up(Slot::Editor) {
            let problem = match text {
                Some(text) => self.edit(page, text).err(),
                None => Some("nothing that can be edited as text has the focus".to_owned()),
            };
            if let Some(problem) = problem {
                self.notice
                    .tell_soon(format!("nothing is edited: {problem}"));
            }
        }
        self.follow_focus();
    }

    fn edit(&mut self, page: PaneId, text: String) -> Result<(), String>
    where
        T::Error: fmt::Display,
    {
        let draft = self.desktop.editor.begin(&text)?;
        let start = Start::Run {
            cwd: self.here.home.clone().unwrap_or(PathBuf::from("/")),
            command: draft.command.clone(),
        };
        match self.terminal(start) {
            Ok(editor) => {
                self.workspace.drop_down_mut().open(Slot::Editor, editor);
                self.edit = Some(Edit {
                    page,
                    draft,
                    before: text,
                });
                Ok(())
            }
            Err(err) => {
                self.desktop.editor.discard(draft);
                Err(err.to_string())
            }
        }
    }

    /// Takes the text back from the editor, which has ended and `failed` or not, and puts it in the field when it changed.
    pub(super) fn edited(&mut self, failed: bool) {
        let Some(edit) = self.edit.take() else {
            return;
        };
        self.focus_pane(edit.page);
        let text = match self.desktop.editor.read(&edit.draft) {
            Ok(text) => without_added_break(&edit.before, text),
            Err(problem) => {
                self.notice.tell_soon(problem);
                return;
            }
        };
        let changed = text != edit.before;
        if failed {
            let left = if changed {
                // Kept, as the editor may as well have crashed.
                format!("; what was written is in {}", edit.draft.path.display())
            } else {
                String::new()
            };
            self.notice.tell_soon(format!(
                "the editor failed, so the page keeps its text{left}"
            ));
        }
        if failed || !changed {
            if !changed {
                self.desktop.editor.discard(edit.draft);
            }
            return;
        }
        let Edit { page, draft, .. } = edit;
        let written = Written { page, draft, text };
        let view = self.workspace.panes().find_map(|item| match item {
            Pane::Page { id, view, .. } if *id == page => Some(view),
            _ => None,
        });
        match view {
            Some(view) => {
                view.write_field(&written.text);
                self.written.push(written);
            }
            None => self.leave_on_clipboard(written, "the page is gone"),
        }
    }

    /// Lets go of the text `page` was given when the page has it, and leaves it where the user finds it otherwise.
    pub(super) fn field_written(&mut self, page: PaneId, taken: bool) {
        let Some(at) = self.written.iter().position(|text| text.page == page) else {
            return;
        };
        let written = self.written.remove(at);
        if taken {
            self.desktop.editor.discard(written.draft);
        } else {
            self.leave_on_clipboard(written, "the page may not have taken the text");
        }
    }

    /// Gives up the text being edited, whatever the editor saved.
    pub(super) fn drop_edit(&mut self) {
        if let Some(edit) = self.edit.take() {
            self.desktop.editor.discard(edit.draft);
        }
    }

    /// Puts a text on the clipboard that is in no field for the reason `why`, or leaves it in its file when it cannot.
    fn leave_on_clipboard(&mut self, written: Written, why: &str) {
        let Written { draft, text, .. } = written;
        let line = match self.clipboard.copy(&text) {
            Ok(()) => {
                self.desktop.editor.discard(draft);
                format!("{why}, so it is on the clipboard")
            }
            Err(_) => format!("{why}; it is in {}", draft.path.display()),
        };
        self.notice.tell_soon(line);
    }
}

/// `written` without the line break editors end the last line with, unless the text had one there `before`.
fn without_added_break(before: &str, mut written: String) -> String {
    if !before.ends_with('\n') && written.ends_with('\n') {
        written.pop();
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_line_break_the_editor_added_is_taken_away() {
        for (before, written, text) in [
            ("a", "a\n", "a"),
            ("", "\n", ""),
            ("a", "b\n\n", "b\n"),
            ("a\n", "b\n", "b\n"),
            ("a", "b", "b"),
        ] {
            let taken = without_added_break(before, written.to_owned());
            assert_eq!(taken, text, "{before:?} {written:?}");
        }
    }
}
