//! Keeping up with what the daemon reports of the sessions the terminals show.

use std::time::Instant;

use super::closing::Kept;
use super::{Flow, PaneOf, StripApp};
use crate::app::call;
use crate::app::drop_down::Slot;
use crate::app::pane::{Origin, Pane};
use crate::domain::attention::Gaze;
use crate::domain::pane_id::PaneId;
use crate::domain::program_notification::ProgramNotification;
use crate::domain::program_status::{Record, Summary};
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::terminals::{Lost, SessionEnd, Terminal, Terminals};

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Keeps `records` as what `session` reports now, and calls the user when that is worth it.
    pub(super) fn status_changed(&mut self, session: u128, records: Vec<Record>, at: Instant) {
        let news = self.workspace.record_status(session, records);
        self.call_for(session, news, at);
    }

    /// Keeps `held` as what all sessions report now, and calls the user for what changed during a break of the feed when that is worth it.
    pub(super) fn statuses_listed(&mut self, held: Vec<(u128, Vec<Record>)>, at: Instant) {
        for (session, news) in self.workspace.hold_statuses(held) {
            self.call_for(session, news, at);
        }
    }

    /// Calls the user for the `news` a change in `session` brought `at` some time, when that is worth it.
    fn call_for(&mut self, session: u128, news: Option<Summary>, at: Instant) {
        // The daemon tells of every session it has, and one without a column here is some other window's to call for.
        let Some(gaze) = self.gaze(session) else {
            return;
        };
        if let Some(status) = self.attention.calls(session, news, gaze, at) {
            let directory = self.workspace.label(session).map(String::as_str);
            self.desktop
                .notifier
                .notify(&call::notification(&status, directory));
        }
    }

    /// Passes on what a program in `session` sent as a notification, when that is worth it.
    pub(super) fn program_notified(
        &mut self,
        session: u128,
        title: Option<&str>,
        body: &str,
        at: Instant,
    ) {
        let Some(said) = ProgramNotification::read(title, body) else {
            return;
        };
        let Some(gaze) = self.gaze(session) else {
            return;
        };
        if self.attention.passes_on(session, &said, gaze, at) {
            let directory = self.workspace.label(session).map(String::as_str);
            self.desktop
                .notifier
                .notify(&call::passed_on(&said, directory));
        }
    }

    /// Where the user looks, as seen from the terminal showing `session`, or `None` when no terminal here shows it.
    fn gaze(&self, session: u128) -> Option<Gaze> {
        let shows = |pane: &PaneOf<T, P>| pane.session() == Some(session);
        if !self.workspace.panes().any(shows) {
            return None;
        }
        Some(if !self.window_focused {
            Gaze::Away
        } else if self.workspace.focused().is_some_and(shows) {
            Gaze::Terminal
        } else {
            Gaze::Window
        })
    }

    /// Every pane that may be seen again, which those of closed columns are while they can be brought back.
    pub(super) fn panes_going_on_mut(&mut self) -> impl Iterator<Item = &mut PaneOf<T, P>> {
        let closed = self.closed.contents_mut().filter_map(Kept::pane_mut);
        self.workspace.panes_mut().chain(closed)
    }

    /// The pane named `pane` among [`Self::panes_going_on_mut`], or `None` once it is gone.
    pub(super) fn pane_mut(&mut self, pane: PaneId) -> Option<&mut PaneOf<T, P>> {
        self.panes_going_on_mut()
            .find(|item| item.id() == Some(pane))
    }

    /// Closes the terminal named `pane` when its shell exited, and keeps it with its last screen when the session was lost or ran a command.
    ///
    /// A pane that is gone, such as one ended after the user closed it, is ignored.
    pub(super) fn session_ended(&mut self, pane: PaneId, end: SessionEnd) -> Flow {
        let failed = match end {
            SessionEnd::Exited { failed } => failed,
            SessionEnd::Lost(lost) => {
                if !lost.may_go_on {
                    self.forget_status_of(pane);
                }
                if let Some(Pane::Terminal { view, control, .. }) = self.pane_mut(pane) {
                    view.keep_screen();
                    control.lose(lost);
                }
                return Flow::Continue;
            }
        };
        let ended = |item: &PaneOf<T, P>| item.terminal_id() == Some(pane);
        if let Some(slot) = self.workspace.drop_down().slot_where(ended) {
            if slot == Slot::Editor {
                self.edited(failed);
            }
            self.close_drop_down(slot);
            return Flow::Continue;
        }
        // Kept, because what a command printed is what it was run for, and nobody typed `exit` to have it gone.
        if let Some(Pane::Terminal {
            view,
            control,
            origin:
                Origin {
                    command: Some(_),
                    ended,
                    unread,
                    ..
                },
            ..
        }) = self.pane_mut(pane)
        {
            *ended = true;
            *unread = view.session();
            if unread.is_some() {
                view.keep_history();
            } else {
                view.keep_screen();
            }
            control.lose(Lost {
                reason: "its command ended".to_owned(),
                may_go_on: false,
            });
            return Flow::Continue;
        }
        // Closed as the user would close it, because the daemon lists a session whose shell has exited for some seconds more unless it is destroyed.
        let index = self.workspace.strip().items().position(ended);
        match index {
            Some(index) => self.close_column(index),
            None => {
                self.end_closed_terminal(pane);
                Flow::Continue
            }
        }
    }

    /// Has the terminal named `pane` go on with everything `session` showed, telling the user why when it could not be read, and ends the session.
    ///
    /// One whose session was ended before, as its column was closed or shows another by now, is ignored.
    pub(super) fn history_kept(&mut self, pane: PaneId, session: u128, read: Result<(), String>) {
        let Some(Pane::Terminal {
            view,
            control,
            origin,
            ..
        }) = self.pane_mut(pane)
        else {
            return;
        };
        if origin.unread.take_if(|unread| *unread == session).is_none() {
            return;
        }
        view.take_up_history();
        control.history_kept(view.as_mut());
        self.terminals.destroy(session);
        if let Err(reason) = read {
            self.notice.tell_soon(format!(
                "what the command printed before its last screen could not be read: {reason}"
            ));
        }
    }

    /// Forgets what the session of the terminal named `pane`, which is gone for good, reported.
    // Not done for one that ended by itself, because the daemon tells of what is over then, and a result is still to be read.
    fn forget_status_of(&mut self, pane: PaneId) {
        let session = self.pane_mut(pane).and_then(|gone| gone.session());
        if let Some(session) = session {
            self.workspace.forget_status(session);
        }
    }

    /// Notes that the user has looked at the terminal showing `session`.
    pub(super) fn see(&mut self, session: u128) {
        self.workspace.see_status(session);
        self.attention.see(session);
    }

    /// Keeps the directory `session` reported with the terminal that shows it, for when the session is gone.
    pub(super) fn remember_directory(&mut self, session: u128) {
        let Some(directory) = self.workspace.local_directory(session) else {
            return;
        };
        let directory = directory.to_path_buf();
        let showing = |pane: &&mut PaneOf<T, P>| pane.session() == Some(session);
        if let Some(Pane::Terminal { origin, .. }) =
            self.panes_going_on_mut().find(showing)
            // A command runs again where it was started, wherever it went from there.
            && origin.command.is_none()
        {
            origin.directory = Some(directory);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use crate::app::pane::Pane;
    use crate::app::strip_app::Flow;
    use crate::app::strip_app::rig::{
        ALT, App, CMD, MINUTE, app_after_a_command, app_running_a_command, app_that_calls,
        app_that_calls_with_its_log, app_with, app_with_two_terminals, ask, end_session,
        enter_copy_mode, history_kept, last_start, lost, press, press_enter, report, report_at,
        report_status, root_record, run_make, say, say_at, shown_state, stroke,
    };
    use crate::domain::key_input::{Key, KeyInput};
    use crate::domain::program_status::{Record, State, StatusEvent};
    use crate::domain::strip_keys::Modifiers;
    use crate::domain::working_dir::CwdChange;
    use crate::port::column_request::Wanted;
    use crate::port::event::AppEvent;
    use crate::port::notifier::Notification;
    use crate::port::pages::Scroll;
    use crate::port::terminals::{SessionEnd, Start};

    /// Has the status feed start, or go on after a break, with what the sessions hold by then.
    fn list_held(app: &mut App, held: Vec<(u128, Vec<Record>)>) {
        let at = Instant::now();
        app.handle(AppEvent::Status(StatusEvent::Available { held, at }));
    }

    fn break_the_feed(app: &mut App) {
        let gone = StatusEvent::Unavailable("gone".to_owned());
        app.handle(AppEvent::Status(gone));
    }

    fn unavailable(app: &mut App) -> Option<String> {
        app.panes_mut().1.unavailable().map(str::to_owned)
    }

    #[test]
    fn a_shell_that_exits_destroys_its_terminal_and_closes_its_column() {
        let (mut app, log) = app_with(&[7, 9]);
        log.borrow().sessions[0].set(Some(7));
        let (pane, _) = log.borrow().opened[0];
        let flow = end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(flow, Flow::Continue);
        assert_eq!(log.borrow().destroyed, vec![7]);
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn the_last_shell_exiting_leaves_the_dashboard_and_the_app_running() {
        let (mut app, log) = app_with(&[]);
        let (pane, _) = log.borrow().opened[0];
        let flow = end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(flow, Flow::Continue);
        assert_eq!(app.strip().len(), 1);
        assert!(matches!(app.strip().focused(), Some(Pane::Dashboard)));
    }

    #[test]
    fn the_end_of_a_session_whose_column_is_already_gone_changes_nothing() {
        for end in [SessionEnd::Exited { failed: false }, lost(true)] {
            let (mut app, log) = app_with(&[]);
            log.borrow().sessions[0].set(Some(3));
            let (pane, _) = log.borrow().opened[0];
            press(&mut app, CMD, "w");
            assert_eq!(end_session(&mut app, pane, end), Flow::Continue);
            assert_eq!(log.borrow().destroyed.len(), 1);
            assert_eq!(app.strip().len(), 1);
        }
    }

    #[test]
    fn a_lost_session_keeps_its_column_and_closing_that_leaves_the_session_alone() {
        let (mut app, log) = app_with(&[7]);
        log.borrow().sessions[0].set(Some(7));
        let (pane, _) = log.borrow().opened[0];
        end_session(&mut app, pane, lost(true));
        assert_eq!(app.strip().len(), 2);
        press(&mut app, CMD, "w");
        assert_eq!(app.strip().len(), 1);
        assert!(log.borrow().destroyed.is_empty());
    }

    #[test]
    fn a_command_attached_to_again_keeps_its_column_when_it_ends() {
        let (mut app, log, pane) = app_running_a_command();
        end_session(&mut app, pane, lost(true));
        press_enter(&mut app);
        assert_eq!(last_start(&log), Some(Start::Attach(5)));
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn a_key_typed_into_a_terminal_takes_what_it_finished_off_the_dashboard() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        assert_eq!(shown_state(&mut app), Some(State::Done));
        press(&mut app, Modifiers::default(), "a");
        assert_eq!(shown_state(&mut app), None);
    }

    #[test]
    fn a_modifier_pressed_alone_leaves_what_a_terminal_finished_on_the_dashboard() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        let alt = KeyInput {
            key: Key::Alt,
            text: None,
            modifiers: ALT,
        };
        app.key(None, &stroke(alt))
            .unwrap_or_else(|_| panic!("a modifier opens nothing"));
        assert_eq!(shown_state(&mut app), Some(State::Done));
    }

    #[test]
    fn passing_over_a_terminal_leaves_what_it_finished_on_the_dashboard() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        press(&mut app, ALT, "h");
        press(&mut app, ALT, "l");
        assert_eq!(shown_state(&mut app), Some(State::Done));
    }

    #[test]
    fn a_terminal_that_waits_off_focus_calls_with_where_it_is() {
        let (mut app, raised) = app_that_calls();
        app.set_window_focused(true);
        app.handle(AppEvent::Cwd(CwdChange {
            session: 4,
            cwd: Some("file:///home/me/src".to_owned()),
        }));
        report(&mut app, 4, "blocked");
        report(&mut app, 5, "blocked");
        assert_eq!(
            *raised.borrow(),
            vec![Notification {
                title: "A terminal waits for you".to_owned(),
                body: "~/src".to_owned(),
            }]
        );
    }

    #[test]
    fn the_focused_terminal_calls_too_while_the_window_is_not_focused() {
        let (mut app, raised) = app_that_calls();
        app.set_window_focused(true);
        app.set_window_focused(false);
        report(&mut app, 5, "blocked");
        assert_eq!(raised.borrow().len(), 1);
    }

    #[test]
    fn a_terminal_calls_again_once_the_user_typed_into_it() {
        let (mut app, raised) = app_that_calls();
        report(&mut app, 5, "blocked");
        report(&mut app, 5, "working");
        report(&mut app, 5, "blocked");
        assert_eq!(raised.borrow().len(), 1);
        press(&mut app, Modifiers::default(), "y");
        report(&mut app, 5, "blocked");
        assert_eq!(raised.borrow().len(), 2);
    }

    #[test]
    fn a_session_without_a_column_calls_nobody() {
        let (mut app, raised) = app_that_calls();
        report(&mut app, 6, "blocked");
        assert!(raised.borrow().is_empty());
    }

    #[test]
    fn what_a_program_says_off_focus_is_passed_on_with_where_it_is() {
        let (mut app, raised) = app_that_calls();
        app.set_window_focused(true);
        app.handle(AppEvent::Cwd(CwdChange {
            session: 4,
            cwd: Some("file:///home/me/src".to_owned()),
        }));
        say(&mut app, 4, "build\ndone");
        say(&mut app, 5, "seen anyway");
        assert_eq!(
            *raised.borrow(),
            vec![Notification {
                title: "A terminal has news".to_owned(),
                body: "~/src\nbuild done".to_owned(),
            }]
        );
    }

    #[test]
    fn what_the_focused_program_says_is_passed_on_while_the_window_is_not_focused() {
        let (mut app, raised) = app_that_calls();
        say(&mut app, 5, "done");
        assert_eq!(raised.borrow().len(), 1);
    }

    #[test]
    fn what_the_terminal_over_the_columns_says_is_passed_on_once_it_is_put_away() {
        let (mut app, log, raised) = app_that_calls_with_its_log();
        app.set_window_focused(true);
        press(&mut app, ALT, "t");
        log.borrow().sessions[2].set(Some(7));
        say(&mut app, 7, "in sight");
        assert!(raised.borrow().is_empty());
        press(&mut app, ALT, "t");
        say(&mut app, 7, "out of sight");
        assert_eq!(raised.borrow().len(), 1);
    }

    #[test]
    fn a_program_says_the_same_again_only_once_the_user_typed_into_its_terminal() {
        let (mut app, raised) = app_that_calls();
        say(&mut app, 5, "done");
        say(&mut app, 5, "done");
        assert_eq!(raised.borrow().len(), 1);
        press(&mut app, Modifiers::default(), "y");
        say(&mut app, 5, "done");
        assert_eq!(raised.borrow().len(), 2);
    }

    #[test]
    fn a_program_that_both_reports_waiting_and_says_so_calls_once_in_either_order() {
        let (mut app, raised) = app_that_calls();
        report(&mut app, 4, "blocked");
        say(&mut app, 4, "may I?");
        say(&mut app, 5, "may I?");
        report(&mut app, 5, "blocked");
        assert_eq!(raised.borrow().len(), 2);
    }

    #[test]
    fn a_status_and_a_notification_sent_apart_both_call_though_the_app_gets_to_them_at_once() {
        let (mut app, raised) = app_that_calls();
        let start = Instant::now();
        report_at(&mut app, 4, "done", start);
        say_at(&mut app, 4, "something else", start + MINUTE);
        say_at(&mut app, 5, "something else", start);
        report_at(&mut app, 5, "done", start + MINUTE);
        assert_eq!(raised.borrow().len(), 4);
    }

    #[test]
    fn what_a_program_says_without_a_column_or_a_word_is_not_passed_on() {
        let (mut app, raised) = app_that_calls();
        say(&mut app, 6, "done");
        say(&mut app, 5, "\u{7}\n");
        assert!(raised.borrow().is_empty());
    }

    #[test]
    fn what_sessions_held_before_the_status_feed_started_calls_nobody() {
        let (mut app, raised) = app_that_calls();
        list_held(&mut app, vec![(4, vec![root_record("blocked")])]);
        assert!(raised.borrow().is_empty());
    }

    #[test]
    fn what_sessions_held_when_the_status_feed_started_late_calls_nobody() {
        let (mut app, raised) = app_that_calls();
        break_the_feed(&mut app);
        list_held(&mut app, vec![(4, vec![root_record("blocked")])]);
        assert!(raised.borrow().is_empty());
    }

    #[test]
    fn a_program_that_began_to_wait_during_a_break_of_the_status_feed_calls() {
        let (mut app, raised) = app_that_calls();
        list_held(&mut app, vec![(4, vec![root_record("working")])]);
        break_the_feed(&mut app);
        let waiting = || vec![root_record("blocked")];
        list_held(
            &mut app,
            vec![(4, waiting()), (5, waiting()), (6, waiting())],
        );
        assert_eq!(raised.borrow().len(), 2);
    }

    #[test]
    fn what_did_not_change_during_a_break_of_the_status_feed_calls_nobody() {
        let (mut app, raised) = app_that_calls();
        let held = || vec![(5, vec![root_record("blocked")])];
        list_held(&mut app, held());
        press(&mut app, Modifiers::default(), "y");
        break_the_feed(&mut app);
        list_held(&mut app, held());
        assert!(raised.borrow().is_empty());
    }

    #[test]
    fn unavailable_status_reaches_the_dashboard() {
        let (mut app, _log) = app_with(&[]);
        assert_eq!(unavailable(&mut app), None);
        let flow = app.handle(AppEvent::Status(StatusEvent::Unavailable(
            "the daemon went away".to_owned(),
        )));
        assert_eq!(flow, Flow::Continue);
        assert_eq!(
            unavailable(&mut app).as_deref(),
            Some("the daemon went away")
        );
        list_held(&mut app, vec![]);
        assert_eq!(unavailable(&mut app), None);
    }

    #[test]
    fn a_result_already_seen_stays_off_the_dashboard_when_the_status_feed_starts_over() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        press(&mut app, Modifiers::default(), "a");
        list_held(&mut app, vec![(4, vec![root_record("done")])]);
        assert_eq!(shown_state(&mut app), None);
        report_status(&mut app, &log, "done");
        assert_eq!(shown_state(&mut app), Some(State::Done));
    }

    #[test]
    fn what_a_session_reported_before_the_status_feed_started_is_shown() {
        let (mut app, log) = app_with(&[4]);
        log.borrow().sessions[0].set(Some(4));
        list_held(&mut app, vec![(4, vec![root_record("working")])]);
        assert_eq!(shown_state(&mut app), Some(State::Working));
    }

    #[test]
    fn a_status_the_daemon_no_longer_holds_is_dropped_when_the_feed_starts_over() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "working");
        list_held(&mut app, vec![]);
        assert_eq!(shown_state(&mut app), None);
    }

    #[test]
    fn a_session_that_is_gone_takes_its_status_off_the_dashboard_and_one_that_may_go_on_keeps_it() {
        for (may_go_on, shown) in [(false, None), (true, Some(State::Working))] {
            let (mut app, log) = app_with(&[]);
            report_status(&mut app, &log, "working");
            let (pane, _) = log.borrow().opened[0];
            end_session(&mut app, pane, lost(may_go_on));
            assert_eq!(shown_state(&mut app), shown, "{may_go_on}");
        }
    }

    #[test]
    fn a_command_that_ends_keeps_what_it_reported_last_on_the_dashboard() {
        let (mut app, _log, pane) = app_running_a_command();
        report(&mut app, 5, "error");
        end_session(&mut app, pane, SessionEnd::Exited { failed: true });
        assert_eq!(shown_state(&mut app), Some(State::Error));
    }

    #[test]
    fn a_command_that_ends_keeps_its_column_and_the_session_until_its_history_is_read() {
        let (mut app, log, pane) = app_after_a_command();
        assert_eq!(app.strip().len(), 3);
        assert_eq!(log.borrow().keeping, [5]);
        assert!(log.borrow().destroyed.is_empty());
        history_kept(&mut app, pane, 5, Ok(()));
        assert_eq!(log.borrow().taken_up, [5]);
        assert_eq!(log.borrow().destroyed, [5]);
        press(&mut app, CMD, "w");
        assert_eq!(app.strip().len(), 2);
        assert_eq!(log.borrow().destroyed, [5]);
    }

    #[test]
    fn a_history_that_cannot_be_read_is_told_and_leaves_no_session_behind() {
        let (mut app, log, pane) = app_after_a_command();
        history_kept(&mut app, pane, 5, Err("why".to_owned()));
        assert_eq!(log.borrow().destroyed, [5]);
        app.notice_mut().keep_up(Instant::now());
        assert_eq!(
            app.notice().text(),
            Some("what the command printed before its last screen could not be read: why")
        );
    }

    #[test]
    fn a_command_whose_column_is_closed_before_its_history_is_read_leaves_no_session_behind() {
        let (mut app, log, pane) = app_after_a_command();
        press(&mut app, CMD, "w");
        assert_eq!(log.borrow().destroyed, [5]);
        history_kept(&mut app, pane, 5, Ok(()));
        assert_eq!(log.borrow().destroyed, [5]);
    }

    #[test]
    fn a_shell_started_in_place_of_a_command_is_left_alone_by_the_history_of_that() {
        let (mut app, log, pane) = app_after_a_command();
        press_enter(&mut app);
        log.borrow().sessions[2].set(Some(6));
        assert_eq!(log.borrow().destroyed, [5]);
        history_kept(&mut app, pane, 5, Err("why".to_owned()));
        assert_eq!(log.borrow().destroyed, [5]);
        assert!(log.borrow().taken_up.is_empty());
        app.notice_mut().keep_up(Instant::now());
        assert_eq!(app.notice().text(), None);
    }

    #[test]
    fn a_command_whose_terminal_cannot_be_opened_anew_still_waits_for_its_history() {
        let (mut app, log, pane) = app_after_a_command();
        log.borrow_mut().refuse_next_open = true;
        let enter = KeyInput {
            key: Key::Enter,
            text: None,
            modifiers: Modifiers::default(),
        };
        assert!(app.key(None, &stroke(enter)).is_err());
        assert!(log.borrow().destroyed.is_empty());
        history_kept(&mut app, pane, 5, Ok(()));
        assert_eq!(log.borrow().destroyed, [5]);
    }

    #[test]
    fn a_terminal_that_tells_nothing_more_goes_on_with_its_last_screen() {
        for end in [lost(true), lost(false), SessionEnd::Exited { failed: true }] {
            let (mut app, log, _pages) = app_with_two_terminals();
            ask(&mut app, 5, Wanted::Terminal(run_make()));
            let (pane, _) = log.borrow().opened[2].clone();
            end_session(&mut app, pane, end);
            assert_eq!(log.borrow().kept_screens, 1);
        }
    }

    #[test]
    fn entering_copy_mode_takes_what_a_terminal_finished_off_the_dashboard() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        enter_copy_mode(&mut app, &log);
        assert_eq!(shown_state(&mut app), None);
    }

    #[test]
    fn scrolling_a_terminal_takes_what_it_finished_off_the_dashboard() {
        let (mut app, log) = app_with(&[]);
        report_status(&mut app, &log, "done");
        press(&mut app, ALT, "u");
        assert_eq!(log.borrow().scrolled, vec![Scroll::HalfPageUp]);
        assert_eq!(shown_state(&mut app), None);
    }
}
