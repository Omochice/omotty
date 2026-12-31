//! Opening terminals and pages where the user asks for them.

use std::path::{Path, PathBuf};

use super::{PaneOf, StripApp};
use crate::app::pane::{Origin, Pane};
use crate::app::terminal_control::TerminalControl;
use crate::port::clipboard::Clipboard;
use crate::port::pages::{Pages, Url};
use crate::port::terminals::{Start, Terminal, Terminals};

/// What a terminal that lost its session gets in its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InPlace {
    /// The same session when it may go on, and otherwise a new one that runs the same.
    Same,
    /// A new shell.
    Shell,
}

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Opens `url` in a new page column after the focused one.
    ///
    /// # Errors
    /// Fails when the page cannot be opened, leaving the strip as it was.
    pub fn open_page(&mut self, url: Url) -> Result<(), P::Error> {
        let id = self.ids.allocate();
        let view = self.pages.open(id, url)?;
        self.workspace.drop_down_mut().put_away();
        self.workspace.strip_mut().open(Pane::page(id, view, None));
        self.follow_focus();
        Ok(())
    }

    /// Opens `url` in place of the focused page, which is closed.
    ///
    /// # Errors
    /// Fails when the page cannot be opened, leaving the focused one as it was.
    // Under a name of its own, so that nothing the closed page still answers is taken for an answer of the new one.
    pub(super) fn replace_focused_page(&mut self, url: Url) -> Result<(), P::Error> {
        let id = self.ids.allocate();
        let opened = Pane::page(id, self.pages.open(id, url)?, None);
        if let Some(focused) = self.workspace.focused_mut() {
            let replaced = std::mem::replace(focused, opened);
            self.release(replaced);
        }
        self.follow_focus();
        Ok(())
    }

    /// Opens a terminal on a new session whose shell starts where the shell of the focused terminal is.
    pub(super) fn open_new_terminal(&mut self, cwd: Option<PathBuf>) -> Result<(), T::Error> {
        let terminal = self.terminal(Start::Create { cwd })?;
        self.workspace.drop_down_mut().put_away();
        self.workspace.strip_mut().open(terminal);
        Ok(())
    }

    /// Where a new shell starts: the directory the focused terminal is in, or the home directory.
    pub(super) fn new_shell_directory(&self) -> Option<PathBuf> {
        // Home rather than no directory, because a shell given none starts where the daemon runs, and that was seen to be `/`.
        self.workspace
            .focused()
            .and_then(|pane| self.directory(pane))
            .or_else(|| self.here.home.clone())
    }

    /// The directory the terminal in `pane` is in, as far as it is known.
    pub(super) fn directory(&self, pane: &PaneOf<T, P>) -> Option<PathBuf> {
        let Pane::Terminal { origin, .. } = pane else {
            return None;
        };
        let session = pane.session();
        session
            .and_then(|session| self.workspace.local_directory(session))
            .map(Path::to_path_buf)
            .or_else(|| origin.directory.clone())
    }

    /// Gives the focused terminal a session `in_place` of the one it lost, in the same directory.
    pub(super) fn reopen_focused(&mut self, in_place: InPlace) -> Result<(), T::Error> {
        self.answer_what_is_known();
        let cwd = self.new_shell_directory();
        let Some(Pane::Terminal {
            id,
            view,
            control,
            origin,
        }) = self.workspace.focused_mut()
        else {
            return Ok(());
        };
        let session = view.session().or(origin.session);
        let may_go_on = control.lost().is_some_and(|lost| lost.may_go_on);
        let command = origin.cut_off(control).cloned();
        let same = in_place == InPlace::Same;
        let start = match (session, command, origin.directory.clone().or(cwd.clone())) {
            (Some(session), _, _) if same && may_go_on => Start::Attach(session),
            (_, Some(command), Some(cwd)) if same => Start::Run { cwd, command },
            _ => Start::Create { cwd },
        };
        let opened = match start {
            // What is known of the session is still so.
            Start::Attach(session) => Origin {
                session: Some(session),
                ..origin.clone()
            },
            _ => Origin {
                edits: origin.edits,
                ..Origin::of(&start)
            },
        };
        **view = self.terminals.open(*id, start, self.font_size)?;
        **control = TerminalControl::default();
        let replaced = std::mem::replace(origin, opened);
        if let Some(session) = replaced.unread {
            self.terminals.destroy(session);
        }
        Ok(())
    }

    /// A terminal whose session starts as `start` says, in no column yet.
    pub(super) fn terminal(&mut self, start: Start) -> Result<PaneOf<T, P>, T::Error> {
        let origin = Origin::of(&start);
        let id = self.ids.allocate();
        Ok(Pane::Terminal {
            id,
            view: Box::new(self.terminals.open(id, start, self.font_size)?),
            control: Box::default(),
            origin,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::app::fake_clipboard::FakeClipboard;
    use crate::app::fake_page::{FakePages, NoPage, PageLog};
    use crate::app::fake_strip_store::left_behind;
    use crate::app::pane::Pane;
    use crate::app::strip_app::rig::{
        ALT, FakeTerminals, Log, Refused, app_running_a_command, app_with, app_with_drop_down,
        app_with_pages, app_with_two_terminals, ask, chord, create_in, desktop, end_session,
        focus_dashboard, here, hold_escape, home, last_start, lost, open_page, press, press_enter,
        press_escape, report_cwd, run_make, settings, stroke, told, typed,
    };
    use crate::app::strip_app::{Flow, KeyFailed, StripApp};
    use crate::domain::key_input::{Key, KeyInput};
    use crate::domain::strip_keys::Modifiers;
    use crate::domain::working_dir::{CwdChange, Locality};
    use crate::port::column_request::Wanted;
    use crate::port::event::AppEvent;
    use crate::port::pages::Url;
    use crate::port::terminals::{SessionEnd, Start};

    #[test]
    fn enter_on_a_terminal_cut_off_from_its_session_attaches_to_it_again_in_place() {
        let (mut app, log) = app_with(&[7, 9]);
        log.borrow().sessions[1].set(Some(9));
        let (pane, _) = log.borrow().opened[1];
        end_session(&mut app, pane, lost(true));
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[2], (pane, Start::Attach(9)));
        assert_eq!(app.strip().len(), 3);
        press(&mut app, Modifiers::default(), "a");
        assert_eq!(log.borrow().keys, vec![typed("a")]);
    }

    #[test]
    fn enter_on_a_terminal_whose_session_is_gone_starts_a_new_shell_where_the_old_one_was() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file:///srv/work");
        let (pane, _) = log.borrow().opened[0];
        end_session(&mut app, pane, lost(false));
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[1], (pane, create_in("/srv/work")));
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn a_new_shell_starts_where_the_old_one_was_seen_last_though_the_daemon_forgot_it() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file:///srv/work");
        let (pane, _) = log.borrow().opened[0];
        let session = log.borrow().sessions[0].get().unwrap();
        app.handle(AppEvent::Cwd(CwdChange { session, cwd: None }));
        end_session(&mut app, pane, lost(false));
        press_enter(&mut app);
        assert_eq!(last_start(&log), Some(create_in("/srv/work")));
    }

    #[test]
    fn enter_on_a_command_that_was_cut_off_runs_it_again_where_it_was_started() {
        let (mut app, log, pane) = app_running_a_command();
        app.handle(AppEvent::Cwd(CwdChange {
            session: 5,
            cwd: Some("file:///tmp".to_owned()),
        }));
        end_session(&mut app, pane, lost(false));
        assert_eq!(
            told(&app).as_deref(),
            Some("the session is gone: why · Enter runs make again · Escape starts a new shell")
        );
        press(&mut app, Modifiers::default(), "x");
        assert_eq!(log.borrow().opened.len(), 2);
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[2], (pane, run_make()));
        assert_eq!(told(&app), None);
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn escape_on_a_command_that_was_cut_off_starts_a_shell_instead() {
        let (mut app, log, pane) = app_running_a_command();
        end_session(&mut app, pane, lost(false));
        press_escape(&mut app);
        assert_eq!(log.borrow().opened[2], (pane, create_in("/srv")));
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn escape_held_on_after_copy_mode_leaves_the_last_screen_of_a_command_there() {
        let (mut app, log, pane) = app_running_a_command();
        end_session(&mut app, pane, lost(false));
        press(&mut app, ALT, "q");
        press_escape(&mut app);
        hold_escape(&mut app);
        assert_eq!(log.borrow().opened.len(), 2);
        press_escape(&mut app);
        assert_eq!(log.borrow().opened.len(), 3);
    }

    #[test]
    fn a_command_is_not_offered_again_over_its_last_screen_in_copy_mode() {
        let (mut app, _log, pane) = app_running_a_command();
        end_session(&mut app, pane, lost(false));
        let offered = told(&app);
        press(&mut app, ALT, "q");
        assert_eq!(told(&app), None);
        press_escape(&mut app);
        assert_eq!(told(&app), offered);
    }

    #[test]
    fn escape_does_nothing_to_a_shell_that_is_gone_or_a_command_that_may_go_on() {
        let (mut app, log) = app_with(&[4]);
        let (shell, _) = log.borrow().opened[0];
        end_session(&mut app, shell, lost(false));
        press_escape(&mut app);
        assert_eq!(log.borrow().opened.len(), 1);
        let (mut app, log, command) = app_running_a_command();
        end_session(&mut app, command, lost(true));
        press_escape(&mut app);
        assert_eq!(log.borrow().opened.len(), 2);
    }

    #[test]
    fn a_terminal_that_cannot_be_reopened_stays_lost() {
        let (mut app, log) = app_with(&[]);
        let (pane, _) = log.borrow().opened[0];
        end_session(&mut app, pane, lost(false));
        log.borrow_mut().refuse_next_open = true;
        let enter = KeyInput {
            key: Key::Enter,
            text: None,
            modifiers: Modifiers::default(),
        };
        assert_eq!(
            app.key(None, &stroke(enter)).err(),
            Some(KeyFailed::Terminal(Refused))
        );
        press_enter(&mut app);
        assert_eq!(log.borrow().opened.len(), 2);
    }

    #[test]
    fn a_terminal_that_fails_to_open_is_reported_and_the_app_goes_on() {
        let (mut app, log) = app_with(&[]);
        log.borrow_mut().refuse_next_open = true;
        let input = KeyInput {
            modifiers: ALT,
            ..typed("c")
        };
        assert_eq!(
            app.key(Some(chord(ALT, "c")), &stroke(input)).err(),
            Some(KeyFailed::Terminal(Refused))
        );
        assert_eq!(app.strip().len(), 2);
        assert_eq!(press(&mut app, ALT, "c"), Flow::Continue);
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn a_new_terminal_starts_in_the_directory_the_focused_one_reported() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file://box/srv/my%20notes");
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/srv/my notes")));
    }

    #[test]
    fn a_new_terminal_starts_in_the_directory_of_the_one_over_the_columns() {
        let (mut app, log) = app_with_drop_down();
        app.handle(AppEvent::Cwd(CwdChange {
            session: 7,
            cwd: Some("file:///srv/over".to_owned()),
        }));
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/srv/over")));
    }

    #[test]
    fn a_new_terminal_starts_at_home_when_the_focused_one_reported_no_directory() {
        let (mut app, log) = app_with(&[]);
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/home/me")));
    }

    #[test]
    fn a_new_terminal_starts_at_home_when_the_focused_one_is_on_another_host() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file://far/srv");
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/home/me")));
    }

    #[test]
    fn a_new_terminal_opened_from_the_dashboard_starts_at_home() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file://box/srv");
        focus_dashboard(&mut app);
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/home/me")));
    }

    #[test]
    fn a_new_terminal_opened_from_a_page_starts_at_home() {
        let (mut app, log) = app_with(&[]);
        report_cwd(&mut app, &log, "file://box/srv");
        open_page(&mut app);
        press(&mut app, ALT, "c");
        assert_eq!(last_start(&log), Some(create_in("/home/me")));
    }

    #[test]
    fn with_no_home_known_a_new_terminal_names_no_directory() {
        let log = Rc::new(RefCell::new(Log::default()));
        let pages = Rc::new(RefCell::new(PageLog::default()));
        let here = Locality {
            home: None,
            ..here()
        };
        let started = StripApp::start(
            FakeTerminals(Rc::clone(&log)),
            FakePages(pages),
            FakeClipboard(Rc::default()),
            desktop(),
            settings(),
            here,
            left_behind(&[]),
        );
        assert!(started.is_ok());
        assert_eq!(last_start(&log), Some(Start::Create { cwd: None }));
    }

    #[test]
    fn alt_b_opens_the_home_page_after_the_focused_column() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        assert_eq!(app.strip().len(), 3);
        assert_eq!(app.strip().focused_index(), 2);
        assert!(matches!(app.strip().focused(), Some(Pane::Page { .. })));
        let opened: Vec<Url> = pages
            .borrow()
            .opened
            .iter()
            .map(|(_, url)| url.clone())
            .collect();
        assert_eq!(opened, vec![home()]);
    }

    #[test]
    fn a_page_that_fails_to_open_is_reported_and_the_strip_stays_as_it_was() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        pages.borrow_mut().refuse_next_open = true;
        let input = KeyInput {
            modifiers: ALT,
            ..typed("b")
        };
        assert_eq!(
            app.key(Some(chord(ALT, "b")), &stroke(input)).err(),
            Some(KeyFailed::Page(NoPage))
        );
        assert_eq!(app.strip().len(), 2);
        assert_eq!(app.strip().focused_index(), 1);
    }

    #[test]
    fn a_shell_started_where_a_command_ended_closes_its_column_when_it_exits() {
        let (mut app, log, _pages) = app_with_two_terminals();
        ask(&mut app, 5, Wanted::Terminal(run_make()));
        let (pane, _) = log.borrow().opened[2].clone();
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        press(&mut app, ALT, "l");
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[3], (pane, create_in("/srv")));
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 3);
    }
}
