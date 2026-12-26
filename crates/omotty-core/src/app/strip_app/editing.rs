//! Editing the text of a page's field in the user's editor, in a terminal over the columns.

use std::fmt;
use std::path::PathBuf;

use super::StripApp;
use crate::app::drop_down::Slot;
use crate::app::pane::Pane;
use crate::domain::pane_id::PaneId;
use crate::port::clipboard::Clipboard;
use crate::port::editor::Draft;
use crate::port::pages::{FieldOutcome, FieldRequest, Page as _, Pages};
use crate::port::terminals::{Start, Terminals};

/// Why a text is in no field when its page was closed.
const PAGE_GONE: &str = "the page is gone";

/// A text that is being edited.
pub(super) struct Edit {
    /// The page it was taken from and is to go back to.
    page: PaneId,
    /// The request it was read for.
    request: FieldRequest,
    draft: Draft,
    before: String,
}

/// A text that a page was given and has not answered for.
pub(super) struct Written {
    page: PaneId,
    /// The request the field was read for, which the answer names.
    request: FieldRequest,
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
            self.field_request = self.field_request.next();
            view.read_field(self.field_request);
        }
    }

    /// Opens the editor on `text`, which `page` answered `request` with, or brings up the one that is open already.
    pub(super) fn field_read(&mut self, page: PaneId, request: FieldRequest, text: Option<String>)
    where
        T::Error: fmt::Display,
    {
        // The page keeps only the field it was asked for last.
        if request != self.field_request {
            return;
        }
        // The user may have gone elsewhere since the page was asked.
        if self.workspace.focused().and_then(Pane::id) != Some(page) {
            return;
        }
        // One text at a time, as the first would otherwise be left without a way back to it.
        if !self.workspace.drop_down_mut().bring_up(Slot::Editor) {
            let problem = match text {
                Some(text) => self.edit(page, request, text).err(),
                None => Some("nothing that can be edited as text has the focus".to_owned()),
            };
            if let Some(problem) = problem {
                self.notice
                    .tell_soon(format!("nothing is edited: {problem}"));
            }
        }
        self.follow_focus();
    }

    fn edit(&mut self, page: PaneId, request: FieldRequest, text: String) -> Result<(), String>
    where
        T::Error: fmt::Display,
    {
        let draft = self.desktop.editor.begin(&text)?;
        let start = Start::Run {
            cwd: self.here.home.clone().unwrap_or(PathBuf::from("/")),
            command: draft.command.clone(),
        };
        match self.terminal(start) {
            Ok(mut editor) => {
                if let Pane::Terminal { origin, .. } = &mut editor {
                    origin.edits = true;
                }
                self.workspace.drop_down_mut().open(Slot::Editor, editor);
                self.edit = Some(Edit {
                    page,
                    request,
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
    ///
    /// Called while the editor is still held, because the focus goes to the page only from an editor in sight.
    pub(super) fn edited(&mut self, failed: bool) {
        let Some(edit) = self.edit.take() else {
            return;
        };
        // The user may have gone elsewhere since the text was saved.
        let in_sight = self.workspace.drop_down().shown_slot() == Some(Slot::Editor);
        if in_sight {
            self.focus_pane(edit.page);
        }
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
        let Edit {
            page,
            request,
            draft,
            ..
        } = edit;
        // Settled first, as the clipboard holds only one when the page closes.
        if let Some(earlier) = self.take_written(|text| text.page == page) {
            self.leave_on_clipboard(
                earlier,
                "the page may not have taken the text before this one",
            );
        }
        let written = Written {
            page,
            request,
            draft,
            text,
        };
        let view = self.workspace.panes().find_map(|item| match item {
            Pane::Page { id, view, .. } if *id == page => Some(view),
            _ => None,
        });
        match view {
            Some(view) => {
                view.write_field(request, &written.text, in_sight);
                self.written.push(written);
            }
            None => self.leave_on_clipboard(written, PAGE_GONE),
        }
    }

    /// Lets go of the text a page was given for the field read for `request` when the page has it, and leaves it where the user finds it otherwise.
    ///
    /// An answer for a text that was settled without it is ignored.
    pub(super) fn field_written(&mut self, request: FieldRequest, outcome: FieldOutcome) {
        let Some(written) = self.take_written(|text| text.request == request) else {
            return;
        };
        match outcome {
            FieldOutcome::Taken => self.desktop.editor.discard(written.draft),
            FieldOutcome::Changed => {
                self.leave_on_clipboard(written, "the field changed while its text was edited");
            }
            FieldOutcome::Refused => {
                self.leave_on_clipboard(written, "the page may not have taken the text");
            }
        }
    }

    /// Leaves the text that `page` was closed without answering for where the user finds it.
    pub(super) fn page_gone(&mut self, page: PaneId) {
        if let Some(written) = self.take_written(|text| text.page == page) {
            self.leave_on_clipboard(written, PAGE_GONE);
        }
    }

    /// Takes out the `wanted` text that no page has answered for yet, of which every page has one at most.
    fn take_written(&mut self, wanted: impl Fn(&Written) -> bool) -> Option<Written> {
        let at = self.written.iter().position(wanted)?;
        Some(self.written.remove(at))
    }

    /// Closes the editor, whose session is gone, and tells the user where the file of the text is.
    // The file is kept even when nothing was saved to it, because editors keep what was not saved beside it.
    pub(super) fn give_edit_up(&mut self) {
        self.close_drop_down(Slot::Editor);
        let Some(edit) = self.edit.take() else {
            return;
        };
        self.focus_pane(edit.page);
        self.notice.tell_soon(format!(
            "the session of the editor is gone, so the page keeps its text; what was saved is in {}",
            edit.draft.path.display()
        ));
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
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::Instant;

    use super::without_added_break;
    use crate::app::fake_clipboard::ClipboardLog;
    use crate::app::fake_editor::{EditorLog, FakeEditor, draft};
    use crate::app::fake_page::{Call, PageLog};
    use crate::app::pane::Pane;
    use crate::app::strip_app::rig::{
        ALT, App, CMD, Log, Shared, app_with_clipboard, end_session, hold_escape, last_start, lost,
        open_page, press, press_enter, press_escape,
    };
    use crate::domain::pane_id::PaneId;
    use crate::port::event::AppEvent;
    use crate::port::pages::{FieldOutcome, FieldRequest};
    use crate::port::terminals::{SessionEnd, Start};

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

    /// An app with the focus on a page of whose field the editor over it has the text "old", with what the test looks at.
    struct Editing {
        app: App,
        log: Shared<Log>,
        pages: Shared<PageLog>,
        clipboard: Shared<ClipboardLog>,
        editor: Shared<EditorLog>,
        page: PaneId,
    }

    fn beside_a_field() -> Editing {
        let (mut app, log, pages, clipboard) = app_with_clipboard(&[4]);
        let editor: Shared<EditorLog> = Rc::default();
        app.desktop.editor = Box::new(FakeEditor(Rc::clone(&editor)));
        open_page(&mut app);
        let (page, _) = pages.borrow().opened[0].clone();
        Editing {
            app,
            log,
            pages,
            clipboard,
            editor,
            page,
        }
    }

    fn editing() -> Editing {
        let mut editing = beside_a_field();
        editing.read(Some("old"));
        editing.log.borrow().sessions[1].set(Some(8));
        editing
    }

    impl Editing {
        /// Has the page answer what its field holds.
        fn read(&mut self, text: Option<&str>) {
            self.answer_to(self.app.field_request, text);
        }

        /// Has the page answer `request` with what its field holds.
        fn answer_to(&mut self, request: FieldRequest, text: Option<&str>) {
            let text = text.map(str::to_owned);
            let pane = self.page;
            self.app.handle(AppEvent::FieldRead {
                pane,
                request,
                text,
            });
        }

        /// Has the page answer what became of the text it was given last.
        fn answer(&mut self, outcome: FieldOutcome) {
            self.answer_for(self.app.field_request, outcome);
        }

        /// Has the page answer what became of the text it was given for `request`.
        fn answer_for(&mut self, request: FieldRequest, outcome: FieldOutcome) {
            self.app.handle(AppEvent::FieldWritten { request, outcome });
        }

        /// Ends the editor after it saved `text`.
        fn end(&mut self, text: &str, failed: bool) {
            self.editor.borrow_mut().saved = text.to_owned();
            let (pane, _) = *self.log.borrow().opened.last().unwrap();
            end_session(&mut self.app, pane, SessionEnd::Exited { failed });
        }

        /// Has the editor lose its session, which `may_go_on` or not.
        fn lose(&mut self, may_go_on: bool) {
            let (pane, _) = *self.log.borrow().opened.last().unwrap();
            end_session(&mut self.app, pane, lost(may_go_on));
        }

        /// What the user is told over the editor.
        fn told_over_the_editor(&self) -> Option<String> {
            match self.app.drop_down() {
                Some(Pane::Terminal {
                    control, origin, ..
                }) => origin.notice(control),
                _ => None,
            }
        }

        fn told(&mut self) -> Option<String> {
            let notice = self.app.notice_mut();
            notice.keep_up(Instant::now());
            notice.text().map(str::to_owned)
        }

        fn focused(&self) -> Option<PaneId> {
            self.app.workspace.focused().and_then(Pane::id)
        }
    }

    #[test]
    fn the_text_of_a_field_is_edited_over_the_page_and_put_back() {
        let mut editing = editing();
        assert_eq!(editing.editor.borrow().begun, ["old"]);
        let start = Start::Run {
            cwd: PathBuf::from("/home/me"),
            command: draft(1).command,
        };
        assert_eq!(last_start(&editing.log), Some(start));
        assert_eq!(editing.app.drop_down().and_then(Pane::session), Some(8));
        editing.end("new\n", false);
        assert_eq!(
            editing.pages.borrow().calls,
            [Call::WriteField {
                request: FieldRequest::default(),
                text: "new".to_owned(),
                focus: true,
            }]
        );
        assert_eq!(editing.focused(), Some(editing.page));
        editing.answer(FieldOutcome::Taken);
        assert_eq!(editing.editor.borrow().discarded, [draft(1)]);
        assert_eq!(editing.told(), None);
    }

    #[test]
    fn a_text_edited_out_of_sight_is_put_back_and_leaves_the_focus() {
        let mut editing = editing();
        press(&mut editing.app, ALT, "h");
        let (terminal, _) = editing.log.borrow().opened[0];
        assert_eq!(editing.focused(), Some(terminal));
        editing.end("new", false);
        assert_eq!(
            editing.pages.borrow().calls,
            [Call::WriteField {
                request: FieldRequest::default(),
                text: "new".to_owned(),
                focus: false,
            }]
        );
        assert_eq!(editing.focused(), Some(terminal));
    }

    #[test]
    fn the_file_of_a_text_stays_until_the_page_has_taken_it() {
        let mut editing = editing();
        editing.end("new", false);
        assert_eq!(editing.editor.borrow().discarded, []);
    }

    #[test]
    fn a_text_left_as_it_was_is_not_put_in_the_field() {
        let mut editing = editing();
        editing.end("old\n", false);
        assert_eq!(editing.pages.borrow().calls, []);
        assert_eq!(editing.editor.borrow().discarded, [draft(1)]);
        assert_eq!(editing.told(), None);
    }

    #[test]
    fn an_editor_that_failed_changes_no_field_and_what_it_saved_stays_in_the_file() {
        let mut unchanged = editing();
        unchanged.end("old", true);
        let told = unchanged.told().unwrap();
        assert_eq!(told, "the editor failed, so the page keeps its text");
        assert_eq!(unchanged.editor.borrow().discarded, [draft(1)]);
        let mut changed = editing();
        changed.end("new", true);
        assert_eq!(changed.pages.borrow().calls, []);
        assert!(changed.told().unwrap().ends_with("is in /drafts/1"));
        assert_eq!(changed.editor.borrow().discarded, []);
    }

    #[test]
    fn escape_on_an_editor_whose_session_is_gone_gives_the_edit_up_and_keeps_the_file() {
        let mut editing = editing();
        editing.lose(false);
        press_escape(&mut editing.app);
        hold_escape(&mut editing.app);
        assert!(editing.app.drop_down().is_none());
        assert_eq!(editing.focused(), Some(editing.page));
        assert_eq!(editing.log.borrow().opened.len(), 2);
        assert_eq!(
            editing.told().as_deref(),
            Some(
                "the session of the editor is gone, so the page keeps its text; what was saved is in /drafts/1"
            )
        );
        assert_eq!(editing.pages.borrow().calls, []);
        assert_eq!(editing.editor.borrow().discarded, []);
        editing.read(Some("other"));
        assert_eq!(editing.editor.borrow().begun, ["old", "other"]);
    }

    #[test]
    fn enter_on_an_editor_whose_session_is_gone_opens_the_same_text_again() {
        let mut editing = editing();
        for _ in 0..2 {
            editing.lose(false);
            assert_eq!(
                editing.told_over_the_editor().as_deref(),
                Some(
                    "the session is gone: why · Enter runs edit /drafts/1 again · Escape gives the edit up"
                )
            );
            press_enter(&mut editing.app);
        }
        editing.end("new", false);
        assert!(matches!(
            editing.pages.borrow().calls[..],
            [Call::WriteField { .. }]
        ));
    }

    #[test]
    fn escape_on_an_editor_that_may_go_on_leaves_it_there() {
        let mut editing = editing();
        editing.lose(true);
        press_escape(&mut editing.app);
        assert!(editing.app.drop_down().is_some());
        assert_eq!(editing.told(), None);
    }

    #[test]
    fn a_text_that_cannot_be_read_back_is_told_of_and_its_file_left() {
        let mut editing = editing();
        editing.editor.borrow_mut().refusal = Some("no /drafts/1".to_owned());
        editing.end("new", false);
        assert_eq!(editing.pages.borrow().calls, []);
        assert_eq!(editing.told().as_deref(), Some("no /drafts/1"));
        assert_eq!(editing.editor.borrow().discarded, []);
    }

    #[test]
    fn a_text_whose_field_is_gone_goes_on_the_clipboard() {
        let mut closed = editing();
        let pane = closed.page;
        closed.app.handle(AppEvent::PageClosed { pane });
        closed.end("new", false);
        let mut replaced = editing();
        replaced.end("new", false);
        replaced.answer(FieldOutcome::Refused);
        for mut editing in [closed, replaced] {
            assert_eq!(editing.clipboard.borrow().copied, ["new"]);
            assert!(editing.told().unwrap().ends_with("on the clipboard"));
            assert_eq!(editing.editor.borrow().discarded, [draft(1)]);
        }
    }

    #[test]
    fn a_text_whose_field_changed_meanwhile_goes_on_the_clipboard_with_the_reason() {
        let mut editing = editing();
        editing.end("new", false);
        editing.answer(FieldOutcome::Changed);
        assert_eq!(editing.clipboard.borrow().copied, ["new"]);
        assert_eq!(
            editing.told().as_deref(),
            Some("the field changed while its text was edited, so it is on the clipboard")
        );
        assert_eq!(editing.editor.borrow().discarded, [draft(1)]);
    }

    #[test]
    fn a_text_whose_page_closes_before_it_answers_goes_on_the_clipboard() {
        let mut closed_itself = editing();
        closed_itself.end("new", false);
        let pane = closed_itself.page;
        closed_itself.app.handle(AppEvent::PageClosed { pane });
        let mut closed_by_the_user = editing();
        closed_by_the_user.end("new", false);
        press(&mut closed_by_the_user.app, CMD, "w");
        for mut editing in [closed_itself, closed_by_the_user] {
            let told = editing.told().unwrap();
            assert_eq!(told, "the page is gone, so it is on the clipboard");
            assert_eq!(editing.editor.borrow().discarded, [draft(1)]);
            editing.answer(FieldOutcome::Refused);
            assert_eq!(editing.clipboard.borrow().copied, ["new"]);
        }
    }

    #[test]
    fn a_text_the_page_never_answered_for_goes_on_the_clipboard_once_it_is_given_another() {
        let mut editing = editing();
        editing.end("first", false);
        editing.read(Some("old"));
        editing.end("second", false);
        assert_eq!(editing.clipboard.borrow().copied, ["first"]);
        assert_eq!(
            editing.told().as_deref(),
            Some("the page may not have taken the text before this one, so it is on the clipboard")
        );
        editing.answer(FieldOutcome::Taken);
        assert_eq!(editing.editor.borrow().discarded, [draft(1), draft(2)]);
        let pane = editing.page;
        editing.app.handle(AppEvent::PageClosed { pane });
        assert_eq!(editing.clipboard.borrow().copied, ["first"]);
    }

    #[test]
    fn a_late_answer_for_a_text_settles_no_newer_one() {
        let mut editing = beside_a_field();
        let mut requests = Vec::new();
        for text in ["first", "second"] {
            press(&mut editing.app, ALT, "e");
            requests.push(editing.app.field_request);
            editing.read(Some("old"));
            editing.end(text, false);
        }
        editing.answer_for(requests[0], FieldOutcome::Taken);
        assert_eq!(editing.editor.borrow().discarded, [draft(1)]);
        editing.answer_for(requests[1], FieldOutcome::Refused);
        assert_eq!(editing.clipboard.borrow().copied, ["first", "second"]);
        assert_eq!(editing.editor.borrow().discarded, [draft(1), draft(2)]);
    }

    #[test]
    fn a_text_that_neither_the_page_nor_the_clipboard_takes_stays_in_its_file() {
        let mut editing = editing();
        editing.clipboard.borrow_mut().refuse_next = true;
        editing.end("new", false);
        editing.answer(FieldOutcome::Refused);
        assert!(editing.told().unwrap().ends_with("is in /drafts/1"));
        assert_eq!(editing.editor.borrow().discarded, []);
    }

    #[test]
    fn without_a_field_or_an_editor_the_user_is_told_why_nothing_happens() {
        let mut nowhere = beside_a_field();
        nowhere.read(None);
        let mut full = beside_a_field();
        full.editor.borrow_mut().refusal = Some("full".to_owned());
        full.read(Some("old"));
        let mut refused = beside_a_field();
        refused.log.borrow_mut().refuse_next_open = true;
        refused.read(Some("old"));
        assert_eq!(refused.editor.borrow().discarded, [draft(1)]);
        for (mut editing, why) in [
            (nowhere, "nothing that can be edited as text has the focus"),
            (full, "full"),
            (refused, "refused"),
        ] {
            assert!(editing.app.drop_down().is_none());
            let told = editing.told().unwrap();
            assert_eq!(told, format!("nothing is edited: {why}"));
        }
    }

    #[test]
    fn an_answer_that_comes_after_the_user_left_the_page_opens_nothing() {
        let mut editing = beside_a_field();
        press(&mut editing.app, ALT, "h");
        editing.read(Some("old"));
        assert!(editing.app.drop_down().is_none());
        assert_eq!(editing.told(), None);
    }

    #[test]
    fn alt_e_asks_the_page_for_the_text_of_its_field() {
        let mut editing = beside_a_field();
        press(&mut editing.app, ALT, "e");
        let request = editing.app.field_request;
        assert_eq!(editing.pages.borrow().calls, [Call::ReadField(request)]);
    }

    #[test]
    fn a_text_goes_back_to_the_field_that_was_asked_for_last() {
        let mut editing = beside_a_field();
        press(&mut editing.app, ALT, "e");
        let first = editing.app.field_request;
        press(&mut editing.app, ALT, "e");
        let last = editing.app.field_request;
        editing.answer_to(first, Some("first"));
        assert!(editing.app.drop_down().is_none());
        editing.answer_to(last, Some("last"));
        assert_eq!(editing.editor.borrow().begun, ["last"]);
        editing.end("new", false);
        assert_eq!(
            editing.pages.borrow().calls.last(),
            Some(&Call::WriteField {
                request: last,
                text: "new".to_owned(),
                focus: true,
            })
        );
    }

    #[test]
    fn an_editor_put_away_comes_up_again_instead_of_another() {
        let mut editing = editing();
        for key in ["e", "t"] {
            press(&mut editing.app, ALT, "t");
            assert!(editing.app.drop_down().is_none());
            press(&mut editing.app, ALT, key);
            assert_eq!(editing.app.drop_down().and_then(Pane::session), Some(8));
        }
        // Not even asked, as the page would take the field asked for last as the one the text goes to.
        assert_eq!(editing.pages.borrow().calls, []);
        assert_eq!(editing.editor.borrow().begun, ["old"]);
    }

    #[test]
    fn a_second_answer_of_the_page_does_not_open_a_second_editor() {
        let mut editing = editing();
        press(&mut editing.app, ALT, "t");
        editing.read(Some("old"));
        assert_eq!(editing.app.drop_down().and_then(Pane::session), Some(8));
        assert_eq!(editing.editor.borrow().begun, ["old"]);
    }

    #[test]
    fn the_shell_over_the_columns_goes_on_beside_the_editor() {
        let mut editing = beside_a_field();
        press(&mut editing.app, ALT, "t");
        editing.log.borrow().sessions[1].set(Some(7));
        press(&mut editing.app, ALT, "t");
        editing.read(Some("old"));
        editing.log.borrow().sessions[2].set(Some(8));
        press(&mut editing.app, CMD, "w");
        assert_eq!(editing.log.borrow().destroyed, [8]);
        press(&mut editing.app, ALT, "t");
        assert_eq!(editing.app.drop_down().and_then(Pane::session), Some(7));
    }

    #[test]
    fn closing_the_editor_gives_the_text_up() {
        let mut editing = editing();
        editing.editor.borrow_mut().saved = "new".to_owned();
        press(&mut editing.app, CMD, "w");
        assert_eq!(editing.pages.borrow().calls, []);
        assert_eq!(editing.editor.borrow().discarded, [draft(1)]);
        assert_eq!(editing.focused(), Some(editing.page));
    }
}
