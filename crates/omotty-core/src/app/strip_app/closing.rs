//! Closing columns, and bringing back those closed last.

use std::time::Instant;

use super::{Flow, KeyFailed, KeyResult, PaneOf, StripApp};
use crate::app::closed_columns::{ClosedColumn, Place};
use crate::app::pane::Pane;
use crate::app::workspace::CloseRequest;
use crate::domain::pane_id::PaneId;
use crate::domain::strip::Column;
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::strip_store::SavedPane;
use crate::port::terminals::Terminals;

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Ends the sessions of the terminals closed so long before `now` that they can no longer be brought back.
    ///
    /// The time a column can be brought back begins with the first call after it was closed, so this is called after every event, and again at [`Self::closed_until`].
    // Told the time here rather than with each event, because closing a column is the only thing an event does that needs it.
    pub fn end_closed(&mut self, now: Instant) {
        let within = self.settings.bring_back_within;
        for column in self.closed.expire(now, within) {
            if let SavedPane::Terminal(terminal) = column.content {
                self.terminals.destroy(terminal.session);
            }
        }
    }

    /// When [`Self::end_closed`] has something to do next.
    pub fn closed_until(&self) -> Option<Instant> {
        self.closed.until()
    }

    /// Leaves the sessions of open columns in the daemon and ends those of closed ones, handing back the terminals to wait on the latter.
    ///
    /// The pages close with their columns, before the engine behind them goes.
    pub fn into_terminals(mut self) -> T {
        for session in self.closed_sessions() {
            self.terminals.destroy(session);
        }
        // Open sessions are not destroyed, so that quitting the app keeps them for a later attach, as closing a felis window does.
        self.terminals
    }

    /// The sessions of the closed terminals, which are to end.
    pub(super) fn closed_sessions(&self) -> Vec<u128> {
        let session = |content: &SavedPane| match content {
            SavedPane::Terminal(terminal) => Some(terminal.session),
            SavedPane::Page(_) | SavedPane::Dashboard => None,
        };
        self.closed.contents().filter_map(session).collect()
    }

    /// Closes the column of the page named `pane`, which closed itself, and hands the focus back to the column that had it before when the page has it.
    ///
    /// A pane no longer in the strip, such as one already closed by the user, is ignored.
    pub(super) fn page_closed(&mut self, pane: PaneId) -> Flow {
        // Whoever opened it, because the engine has ended the page already and a column kept for it could only show its last picture.
        let closed = self
            .workspace
            .strip()
            .items()
            .position(|item| matches!(item, Pane::Page { id, .. } if *id == pane));
        let Some(index) = closed else {
            return Flow::Continue;
        };
        if index == self.workspace.strip().focused_index() {
            self.focus_previous_under_the_drop_down();
        }
        self.close_column(index)
    }

    /// Focuses the column that had the focus before, if there is one, without putting away the terminal over the columns.
    // The neighbour that would take the place of a closed column may be a shell, which would run what the user goes on typing for the page.
    fn focus_previous_under_the_drop_down(&mut self) {
        let strip = self.workspace.strip_mut();
        let previous = self.trail.previous();
        let index = strip.items().position(|pane| Some(&pane.id()) == previous);
        if let Some(index) = index {
            strip.focus(index);
        }
    }

    /// Closes the column at `index`, whose content ended by itself, leaving the focus where it is when another column has it.
    pub(super) fn close_column(&mut self, index: usize) -> Flow {
        self.answer_what_is_known();
        if let Some(closed) = self.workspace.strip_mut().close(index) {
            self.release(closed);
        }
        self.follow_focus();
        self.flow()
    }

    pub(super) fn close_focused(&mut self) -> Flow {
        match self.workspace.close_request(Pane::facts) {
            CloseRequest::Quit => Flow::Quit,
            CloseRequest::Keep => Flow::Continue,
            CloseRequest::Close => {
                self.close_for_a_while(self.workspace.strip().focused_index());
                self.flow()
            }
        }
    }

    /// Closes the column at `index` so that it can be brought back for as long as the settings say.
    fn close_for_a_while(&mut self, index: usize) {
        let place = Place::of(index, self.workspace.strip(), Pane::id);
        self.answer_what_is_known();
        let Some(pane) = self.workspace.strip_mut().close(index) else {
            return;
        };
        let content = if self.settings.bring_back_within.is_zero() {
            None
        } else {
            self.saved_unless_lost(&pane)
        };
        match (pane, &content) {
            // Dropped alone, which leaves the session running.
            (Pane::Terminal { .. }, Some(_)) => {}
            (pane, _) => self.release(pane),
        }
        if let (Some(content), Some(place)) = (content, place) {
            self.closed.keep(ClosedColumn { content, place });
        }
    }

    /// Opens the column closed last again where it was, if it can still be brought back.
    pub(super) fn bring_back(&mut self) -> KeyResult<T, P, C> {
        let Some(closed) = self.closed.take_last() else {
            return Ok(Flow::Continue);
        };
        let ClosedColumn { content, place } = closed.clone();
        let opened = match content {
            SavedPane::Terminal(terminal) => {
                self.attach_again(terminal).map_err(KeyFailed::Terminal)
            }
            SavedPane::Page(url) => self.load_again(url).map_err(KeyFailed::Page),
            SavedPane::Dashboard => Ok(Pane::Dashboard),
        };
        // Kept for another try, for as long again as at first.
        let item = opened.inspect_err(|_| self.closed.keep(closed))?;
        let strip = self.workspace.strip_mut();
        let column = Column {
            item,
            share: place.share,
        };
        let index = strip.insert(place.index_in(strip, Pane::id), column);
        strip.focus(index);
        self.workspace.drop_down_mut().put_away();
        Ok(Flow::Continue)
    }

    /// What it takes to bring `pane` back once it is closed, or `None` when closing it takes nothing away.
    fn saved_unless_lost(&self, pane: &PaneOf<T, P>) -> Option<SavedPane> {
        match pane {
            // One that lost its session has nothing left that closing it would take away.
            Pane::Terminal { control, .. } if control.lost().is_some() => None,
            _ => self.saved(pane),
        }
    }

    /// Hands the content of a closed column back to the adapter that opened it.
    pub(super) fn release(&mut self, closed: Pane<T::Terminal, P::Page>) {
        match closed {
            Pane::Terminal { ref origin, .. } if let Some(session) = origin.unread => {
                self.terminals.destroy(session);
            }
            // A lost session is left alone: it is gone already, or another window may have taken it over.
            Pane::Terminal { ref control, .. } if control.lost().is_some() => {}
            Pane::Terminal { .. } if let Some(session) = closed.session() => {
                self.terminals.destroy(session);
            }
            Pane::Terminal { view, .. } => self.terminals.destroy_once_known(*view),
            Pane::Page { id, view, .. } => {
                self.pages.close(*view);
                self.page_gone(id);
            }
            Pane::Dashboard => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use crate::app::fake_page::PageLog;
    use crate::app::pane::Pane;
    use crate::app::strip_app::rig::{
        ALT, App, CMD, Log, MINUTE, Refused, Shared, app_that_calls, app_with, app_with_pages, ask,
        chord, end_session, enter_copy_mode, focus_dashboard, home, last_start, lost, open_page,
        page_states, pane_ids, press, report, run_make, shown_sessions, stroke, typed,
    };
    use crate::app::strip_app::{Flow, KeyFailed};
    use crate::domain::key_input::KeyInput;
    use crate::domain::pane_id::PaneId;
    use crate::domain::strip::Share;
    use crate::domain::strip_keys::Modifiers;
    use crate::port::column_request::Wanted;
    use crate::port::event::AppEvent;
    use crate::port::pages::Url;
    use crate::port::terminals::{SessionEnd, Start};

    const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..CMD };

    #[test]
    fn closing_the_dashboard_keeps_it_while_terminals_remain() {
        let (mut app, log) = app_with(&[]);
        focus_dashboard(&mut app);
        assert_eq!(press(&mut app, CMD, "w"), Flow::Continue);
        assert_eq!(app.strip().len(), 2);
        assert!(log.borrow().destroyed.is_empty());
    }

    #[test]
    fn closing_the_dashboard_once_it_is_alone_ends_the_app() {
        let (mut app, log) = app_with(&[]);
        log.borrow().sessions[0].set(Some(3));
        assert_eq!(press(&mut app, CMD, "w"), Flow::Continue);
        assert_eq!(log.borrow().destroyed, vec![3]);
        assert_eq!(app.strip().len(), 1);
        assert_eq!(press(&mut app, CMD, "w"), Flow::Quit);
    }

    #[test]
    fn closing_a_terminal_the_daemon_has_not_answered_for_ends_its_session_later() {
        let (mut app, log) = app_with(&[]);
        press(&mut app, CMD, "w");
        press(&mut app, ALT, "t");
        press(&mut app, CMD, "w");
        let log = log.borrow();
        assert!(log.destroyed.is_empty());
        let [column, over_the_columns] = &log.destroyed_once_known[..] else {
            panic!("{} sessions end later", log.destroyed_once_known.len());
        };
        assert!(Rc::ptr_eq(column, &log.sessions[0]));
        assert!(Rc::ptr_eq(over_the_columns, &log.sessions[1]));
    }

    #[test]
    fn cmd_w_on_a_page_hands_it_back_to_be_closed() {
        let (mut app, log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let (pane, _) = pages.borrow().opened[0].clone();
        assert_eq!(press(&mut app, CMD, "w"), Flow::Continue);
        assert_eq!(pages.borrow().closed, vec![pane]);
        assert_eq!(pages.borrow().dropped, vec!["page"]);
        assert!(log.borrow().destroyed.is_empty());
        assert_eq!(app.strip().len(), 2);
    }

    /// An app holding the terminals of `sessions`, the last of them focused, whose closed columns can be brought back for a minute.
    fn app_that_brings_back(sessions: &[u128]) -> (App, Shared<Log>, Shared<PageLog>) {
        let (mut app, log, pages) = app_with_pages(sessions);
        app.settings.bring_back_within = MINUTE;
        for (opened, session) in log.borrow().sessions.iter().zip(sessions) {
            opened.set(Some(*session));
        }
        (app, log, pages)
    }

    #[test]
    fn a_closed_terminal_ends_once_it_can_no_longer_be_brought_back() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5]);
        let start = Instant::now();
        press(&mut app, CMD, "w");
        assert_eq!(shown_sessions(&app), [Some(4)]);
        app.end_closed(start);
        assert_eq!(app.closed_until(), Some(start + MINUTE));
        app.end_closed(start + MINUTE - Duration::from_secs(1));
        assert!(log.borrow().destroyed.is_empty());
        app.end_closed(start + MINUTE);
        assert_eq!(log.borrow().destroyed, vec![5]);
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(app.strip().len(), 2);
        assert_eq!(app.closed_until(), None);
    }

    #[test]
    fn a_terminal_brought_back_shows_its_session_where_it_was_with_the_share_it_had() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5, 6]);
        press(&mut app, ALT, "2");
        press(&mut app, ALT, "f");
        press(&mut app, CMD, "w");
        press(&mut app, ALT, "0");
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(last_start(&log), Some(Start::Attach(5)));
        assert_eq!(shown_sessions(&app), [Some(4), Some(5), Some(6)]);
        assert_eq!(app.strip().focused_index(), 2);
        assert_eq!(app.strip().columns()[2].share, Share::TwoThirds);
        app.end_closed(Instant::now() + 2 * MINUTE);
        assert!(log.borrow().destroyed.is_empty());
    }

    #[test]
    fn a_column_brought_back_puts_the_terminal_over_the_columns_away() {
        let (mut app, _log, _pages) = app_that_brings_back(&[4, 5]);
        press(&mut app, CMD, "w");
        press(&mut app, ALT, "t");
        assert!(app.drop_down().is_some());
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(app.strip().len(), 3);
        assert!(app.drop_down().is_none());
    }

    #[test]
    fn a_terminal_can_be_closed_before_the_daemon_has_answered_for_it() {
        let (mut app, log) = app_with(&[4]);
        press(&mut app, CMD, "w");
        assert_eq!(log.borrow().destroyed, vec![4]);
    }

    #[test]
    fn columns_come_back_one_by_one_from_the_one_closed_last() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5, 6]);
        press(&mut app, ALT, "1");
        press(&mut app, CMD, "w");
        press(&mut app, CMD, "w");
        for (nth, session) in [(3, 5), (4, 4)] {
            press(&mut app, CMD_SHIFT, "t");
            assert_eq!(last_start(&log), Some(Start::Attach(session)));
            log.borrow().sessions[nth].set(Some(session));
        }
        assert_eq!(shown_sessions(&app), [Some(4), Some(5), Some(6)]);
    }

    #[test]
    fn a_page_comes_back_at_its_address() {
        let (mut app, _log, pages) = app_that_brings_back(&[4]);
        open_page(&mut app);
        let address = Url::parse("https://where.test/now").unwrap();
        *page_states(&pages)[0].url.borrow_mut() = Some(address.clone());
        press(&mut app, CMD, "w");
        assert_eq!(pages.borrow().closed.len(), 1);
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(pages.borrow().opened[1].1, address);
        assert_eq!(app.strip().focused_index(), 2);
    }

    #[test]
    fn what_ends_a_column_that_was_closed_already_does_not_end_the_one_brought_back() {
        let (mut app, log, _pages) = app_that_brings_back(&[4]);
        let (before, _) = log.borrow().opened[0];
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        end_session(&mut app, before, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn a_command_brought_back_keeps_its_column_when_it_ends() {
        let (mut app, log, _pages) = app_that_brings_back(&[4]);
        ask(&mut app, 4, Wanted::Terminal(run_make()));
        log.borrow().sessions[1].set(Some(5));
        press(&mut app, ALT, "2");
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        let (pane, _) = log.borrow().opened[2];
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn a_column_whose_content_ended_by_itself_does_not_come_back() {
        let (mut app, log, pages) = app_that_brings_back(&[4, 5]);
        open_page(&mut app);
        *page_states(&pages)[0].url.borrow_mut() = Some(home());
        let (page, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageClosed { pane: page });
        let (terminal, _) = log.borrow().opened[1];
        end_session(&mut app, terminal, SessionEnd::Exited { failed: false });
        assert_eq!(log.borrow().destroyed, vec![5]);
        let (cut_off, _) = log.borrow().opened[0];
        end_session(&mut app, cut_off, lost(true));
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(app.strip().len(), 1);
    }

    #[test]
    fn a_column_that_cannot_be_brought_back_can_be_tried_again() {
        let (mut app, log, _pages) = app_that_brings_back(&[4]);
        press(&mut app, CMD, "w");
        log.borrow_mut().refuse_next_open = true;
        let input = KeyInput {
            modifiers: CMD_SHIFT,
            ..typed("t")
        };
        assert_eq!(
            app.key(Some(chord(CMD_SHIFT, "t")), &stroke(input)).err(),
            Some(KeyFailed::Terminal(Refused))
        );
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn quitting_ends_what_was_closed_and_leaves_what_is_open() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5]);
        press(&mut app, CMD, "w");
        drop(app.into_terminals());
        assert_eq!(log.borrow().destroyed, vec![5]);
    }

    #[test]
    fn a_closed_terminal_is_off_the_dashboard_and_calls_nobody_until_it_is_back() {
        let (mut app, raised) = app_that_calls();
        app.settings.bring_back_within = MINUTE;
        press(&mut app, CMD, "w");
        report(&mut app, 5, "blocked");
        assert!(raised.borrow().is_empty());
        app.list_columns_on_the_dashboard();
        assert_eq!(app.panes_mut().1.rows().len(), 1);
    }

    /// Opens a page and another that it asks for, naming both.
    fn open_page_with_a_requested_one(app: &mut App, pages: &RefCell<PageLog>) -> (PaneId, PaneId) {
        open_page(app);
        let (opener, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageRequested { opener });
        let (requested, _) = pages.borrow().opened_for[0];
        (opener, requested)
    }

    #[test]
    fn a_page_another_asked_for_takes_its_column_along_when_it_closes_itself() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        let (opener, requested) = open_page_with_a_requested_one(&mut app, &pages);
        let flow = app.handle(AppEvent::PageClosed { pane: requested });
        assert_eq!(flow, Flow::Continue);
        assert_eq!(pages.borrow().closed, vec![requested]);
        assert_eq!(pane_ids(&app)[1..], [opener]);
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(opener));
    }

    #[test]
    fn a_page_that_closes_itself_hands_the_focus_back_to_the_column_that_had_it() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        focus_dashboard(&mut app);
        let (opener, requested) = open_page_with_a_requested_one(&mut app, &pages);
        assert_eq!(app.strip().focused_index(), 2);
        app.handle(AppEvent::PageClosed { pane: requested });
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(opener));
        press(&mut app, ALT, "a");
        assert_eq!(app.strip().focused_index(), 0);
    }

    #[test]
    fn a_page_closing_itself_under_the_terminal_over_the_columns_leaves_that_in_sight() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        let (opener, requested) = open_page_with_a_requested_one(&mut app, &pages);
        press(&mut app, ALT, "t");
        app.handle(AppEvent::PageClosed { pane: requested });
        assert!(app.drop_down().is_some());
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(opener));
    }

    #[test]
    fn a_page_closing_itself_out_of_focus_leaves_the_focus_where_it_is() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        let (_, requested) = open_page_with_a_requested_one(&mut app, &pages);
        press(&mut app, ALT, "c");
        let focused = app.strip().focused().and_then(Pane::id);
        app.handle(AppEvent::PageClosed { pane: requested });
        assert_eq!(pages.borrow().closed, vec![requested]);
        assert_eq!(app.strip().focused().and_then(Pane::id), focused);
    }

    #[test]
    fn a_page_the_user_opened_takes_its_column_along_too() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let (pane, _) = pages.borrow().opened[0].clone();
        assert_eq!(app.handle(AppEvent::PageClosed { pane }), Flow::Continue);
        assert_eq!(pages.borrow().closed, vec![pane]);
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn a_page_that_closed_itself_after_its_column_did_changes_nothing() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        let (_, requested) = open_page_with_a_requested_one(&mut app, &pages);
        press(&mut app, CMD, "w");
        app.handle(AppEvent::PageClosed { pane: requested });
        assert_eq!(pages.borrow().closed, vec![requested]);
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn handing_back_the_terminals_drops_the_pages_before_their_engine() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_page(&mut app);
        drop(app.into_terminals());
        assert_eq!(pages.borrow().dropped, vec!["page", "page", "pages"]);
    }

    #[test]
    fn closing_a_terminal_in_copy_mode_destroys_its_session_as_usual() {
        let (mut app, log) = app_with(&[]);
        log.borrow().sessions[0].set(Some(3));
        enter_copy_mode(&mut app, &log);
        assert_eq!(press(&mut app, CMD, "w"), Flow::Continue);
        assert_eq!(log.borrow().destroyed, vec![3]);
        assert_eq!(app.strip().len(), 1);
    }
}
