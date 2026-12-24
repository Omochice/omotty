//! Closing columns, and bringing back those closed last.

use std::time::Instant;

use super::{Flow, KeyFailed, KeyResult, PaneOf, StripApp};
use crate::app::closed_columns::{ClosedColumn, Place};
use crate::app::pane::Pane;
use crate::app::restore::PageAgain;
use crate::app::workspace::CloseRequest;
use crate::domain::pane_id::PaneId;
use crate::domain::strip::Column;
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::strip_store::SavedTerminal;
use crate::port::terminals::Terminals;

/// What is kept of a closed column to bring it back with.
pub(super) enum Kept<V, W> {
    /// The pane itself, whose session goes on as if it were still open.
    Pane(Pane<V, W>),
    /// What it takes to open a page again.
    // Not the page itself, which would go on out of sight with whatever it plays and runs.
    Page(PageAgain),
}

impl<V, W> Kept<V, W> {
    fn pane(&self) -> Option<&Pane<V, W>> {
        match self {
            Self::Pane(pane) => Some(pane),
            Self::Page(_) => None,
        }
    }

    /// The pane, if it was kept.
    pub(super) fn pane_mut(&mut self) -> Option<&mut Pane<V, W>> {
        match self {
            Self::Pane(pane) => Some(pane),
            Self::Page(_) => None,
        }
    }
}

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Ends the sessions of the terminals closed so long before `now` that they can no longer be brought back.
    ///
    /// The time a column can be brought back begins with the first call after it was closed, so this is called after every event, and again at [`Self::closed_until`].
    // Told the time here rather than with each event, because closing a column is the only thing an event does that needs it.
    pub fn end_closed(&mut self, now: Instant) {
        let within = self.settings.bring_back_within;
        for column in self.closed.expire(now, within) {
            self.end_kept(column.content);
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
        while let Some(column) = self.closed.take_last() {
            self.end_kept(column.content);
        }
        // Open sessions are not destroyed, so that quitting the app keeps them for a later attach, as closing a felis window does.
        self.terminals
    }

    /// What it takes to show the closed terminals again whose sessions are to end.
    pub(super) fn saved_closed_terminals(&self) -> Vec<SavedTerminal> {
        let panes = self.closed.contents().filter_map(Kept::pane);
        // Without those that were lost, which are not this window's to end.
        let to_end = panes.filter(
            |pane| matches!(pane, Pane::Terminal { control, .. } if control.lost().is_none()),
        );
        to_end
            .filter_map(|pane| self.saved_terminal(pane))
            .collect()
    }

    /// Ends the terminal named `pane` if its column is closed, so that it can no longer be brought back.
    pub(super) fn end_closed_terminal(&mut self, pane: PaneId) {
        let named = |kept: &Kept<T::Terminal, P::Page>| {
            kept.pane().and_then(Pane::terminal_id) == Some(pane)
        };
        if let Some(kept) = self.closed.take_where(named) {
            self.end_kept(kept);
        }
    }

    fn end_kept(&mut self, kept: Kept<T::Terminal, P::Page>) {
        if let Kept::Pane(pane) = kept {
            self.release(pane);
        }
    }

    /// Closes the column of the page named `pane`, which closed itself, and hands the focus, when the page has it, to the page that opened it, or to the column that had it before when there is none.
    ///
    /// A pane no longer in the strip, such as one already closed by the user, is ignored.
    pub(super) fn page_closed(&mut self, pane: PaneId) -> Flow {
        // Whoever opened it, because the engine has ended the page already and a column kept for it could only show its last picture.
        let closed =
            self.workspace
                .strip()
                .items()
                .enumerate()
                .find_map(|(index, item)| match item {
                    Pane::Page { id, opener, .. } if *id == pane => Some((index, *opener)),
                    _ => None,
                });
        let Some((index, opener)) = closed else {
            return Flow::Continue;
        };
        if index == self.workspace.strip().focused_index() {
            self.focus_opener_or_previous(opener);
        }
        self.close_column(index)
    }

    /// Focuses the page named `opener`, or else the column that had the focus before, if there is either, without putting away the terminal over the columns.
    // The neighbour that would take the place of a closed column may be a shell, which would run what the user goes on typing for the page.
    // So may the column that had the focus before, when the user only looked something up there.
    fn focus_opener_or_previous(&mut self, opener: Option<PaneId>) {
        let strip = self.workspace.strip_mut();
        let place_of = |name: Option<PaneId>| strip.items().position(|pane| pane.id() == name);
        let opener = opener.and_then(|opener| place_of(Some(opener)));
        let index = opener.or_else(|| place_of(*self.trail.previous()?));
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
        let Some(place) = Place::of(index, self.workspace.strip(), Pane::id) else {
            return;
        };
        self.answer_what_is_known();
        let Some(pane) = self.workspace.strip_mut().close(index) else {
            return;
        };
        if self.settings.bring_back_within.is_zero() {
            self.release(pane);
        } else if let Some(content) = self.put_aside(pane) {
            self.closed.keep(ClosedColumn { content, place });
        }
    }

    /// What to keep of `pane`, whose column is closed, or `None` when there is nothing to bring back.
    fn put_aside(&mut self, mut pane: PaneOf<T, P>) -> Option<Kept<T::Terminal, P::Page>> {
        match &mut pane {
            Pane::Terminal { control, .. } => {
                control.leave();
                Some(Kept::Pane(pane))
            }
            Pane::Page { view, control, .. } => {
                let held_back = control.held_back().is_some();
                let url = control.address(view.as_ref());
                self.release(pane);
                url.map(|url| Kept::Page(PageAgain { url, held_back }))
            }
            Pane::Dashboard => Some(Kept::Pane(pane)),
        }
    }

    /// Puts the column closed last where it was, if it can still be brought back.
    pub(super) fn bring_back(&mut self) -> KeyResult<T, P, C> {
        let Some(ClosedColumn { content, place }) = self.closed.take_last() else {
            return Ok(Flow::Continue);
        };
        let item = match content {
            Kept::Pane(pane) => pane,
            Kept::Page(page) => self.open_again(page.clone()).map_err(|err| {
                // Kept for another try, for as long again as at first.
                let content = Kept::Page(page);
                self.closed.keep(ClosedColumn { content, place });
                KeyFailed::Page(err)
            })?,
        };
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

    use crate::app::fake_page::{NoPage, PageLog};
    use crate::app::pane::Pane;
    use crate::app::strip_app::rig::{
        ALT, ALT_SHIFT, App, CMD, CMD_SHIFT, Log, MINUTE, Shared, app_after_a_command,
        app_running_a_command, app_that_calls, app_with, app_with_pages, chord, create_in,
        end_session, enter_copy_mode, focus_dashboard, font_sizes, history_kept, home,
        in_copy_mode, last_start, lost, open_page, page_states, pane_ids, press, press_enter,
        report, report_cwd, report_status, shown_sessions, shown_state, stroke, told, typed,
    };
    use crate::app::strip_app::{Flow, KeyFailed};
    use crate::app::terminal_control::{Spot, Wheel};
    use crate::domain::cell_grid::CellGrid;
    use crate::domain::geometry::Point;
    use crate::domain::key_input::KeyInput;
    use crate::domain::pane_id::PaneId;
    use crate::domain::strip::Share;
    use crate::domain::strip_keys::Modifiers;
    use crate::domain::wheel::Turn;
    use crate::domain::working_dir::CwdChange;
    use crate::port::event::AppEvent;
    use crate::port::pages::Url;
    use crate::port::terminals::{SessionEnd, Start};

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
        let (mut app, _log, _pages) = app_that_brings_back(&[4, 5, 6]);
        press(&mut app, ALT, "1");
        press(&mut app, CMD, "w");
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(shown_sessions(&app), [Some(5), Some(6)]);
        press(&mut app, CMD_SHIFT, "t");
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
    fn a_terminal_brought_back_is_the_one_that_was_closed() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5]);
        let before = pane_ids(&app);
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(pane_ids(&app), before);
        assert_eq!(log.borrow().opened.len(), 2);
    }

    #[test]
    fn terminals_closed_side_by_side_stand_side_by_side_again_wherever_that_is_by_now() {
        let (mut app, _log, _pages) = app_that_brings_back(&[4, 5, 6]);
        press(&mut app, CMD, "w");
        press(&mut app, CMD, "w");
        focus_dashboard(&mut app);
        press(&mut app, ALT, "c");
        press(&mut app, CMD_SHIFT, "t");
        press(&mut app, ALT_SHIFT, "l");
        press(&mut app, ALT, "c");
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(
            shown_sessions(&app),
            [None, Some(4), Some(5), Some(6), None]
        );
    }

    #[test]
    fn a_terminal_the_daemon_has_not_answered_for_can_be_brought_back() {
        let (mut app, log, _pages) = app_that_brings_back(&[]);
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(app.strip().len(), 2);
        press(&mut app, CMD, "w");
        drop(app.into_terminals());
        assert_eq!(log.borrow().destroyed_once_known.len(), 1);
    }

    #[test]
    fn a_terminal_closed_in_copy_mode_comes_back_without_it() {
        let (mut app, log, _pages) = app_that_brings_back(&[4]);
        enter_copy_mode(&mut app, &log);
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(in_copy_mode(&app), 0);
    }

    #[test]
    fn a_closed_terminal_is_out_of_reach_until_it_is_back() {
        let (mut app, log, _pages) = app_that_brings_back(&[4]);
        let (pane, _) = log.borrow().opened[0];
        let wheel = Wheel {
            turn: Turn::Notches(1.0),
            lines_per_notch: 1.0,
            modifiers: Modifiers::default(),
            spot: Spot {
                at: Point { x: 0.0, y: 0.0 },
                grid: CellGrid {
                    origin: Point { x: 0.0, y: 0.0 },
                    cell_width: 10.0,
                    cell_height: 20.0,
                    rows: 4,
                    cols: 9,
                },
            },
        };
        press(&mut app, CMD, "w");
        assert!(!app.has_pane(pane));
        assert!(!app.wheel_on_terminal(pane, wheel));
        press(&mut app, CMD_SHIFT, "t");
        assert!(app.has_pane(pane));
        assert!(app.wheel_on_terminal(pane, wheel));
    }

    #[test]
    fn a_terminal_brought_back_has_the_font_size_set_meanwhile() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5]);
        press(&mut app, CMD, "w");
        press(&mut app, CMD, "=");
        let sizes = font_sizes(&log);
        assert_eq!(sizes[0], sizes[1]);
    }

    #[test]
    fn a_shell_that_exits_while_it_is_closed_ends_and_does_not_come_back() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5]);
        let (pane, _) = log.borrow().opened[1];
        press(&mut app, CMD, "w");
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(log.borrow().destroyed, vec![5]);
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(shown_sessions(&app), [Some(4)]);
        app.end_closed(Instant::now() + 2 * MINUTE);
        assert_eq!(log.borrow().destroyed, vec![5]);
    }

    #[test]
    fn a_shell_brought_back_closes_its_column_when_it_exits() {
        let (mut app, log, _pages) = app_that_brings_back(&[4]);
        let (pane, _) = log.borrow().opened[0];
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(app.strip().len(), 1);
    }

    /// An app that brings back closed columns, whose focused terminal runs a command as session 5, with the name of its pane.
    fn app_closing_a_command() -> (App, Shared<Log>, PaneId) {
        let (mut app, log, pane) = app_running_a_command();
        app.settings.bring_back_within = MINUTE;
        press(&mut app, CMD, "w");
        (app, log, pane)
    }

    #[test]
    fn a_command_that_ends_while_it_is_closed_comes_back_with_everything_it_printed() {
        let (mut app, log, pane) = app_closing_a_command();
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        assert_eq!(log.borrow().keeping, vec![5]);
        assert!(log.borrow().destroyed.is_empty());
        history_kept(&mut app, pane, 5, Ok(()));
        assert_eq!(log.borrow().taken_up, vec![5]);
        assert_eq!(log.borrow().destroyed, vec![5]);
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(app.strip().len(), 3);
        let told = told(&app).unwrap();
        assert!(told.contains("its command ended"), "{told}");
    }

    #[test]
    fn a_command_that_ended_while_it_was_closed_is_not_read_on_once_its_time_is_up() {
        let (mut app, log, pane) = app_closing_a_command();
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        let start = Instant::now();
        app.end_closed(start);
        app.end_closed(start + MINUTE);
        assert_eq!(log.borrow().destroyed, vec![5]);
        history_kept(&mut app, pane, 5, Ok(()));
        assert_eq!(log.borrow().destroyed, vec![5]);
    }

    #[test]
    fn a_session_lost_while_it_was_closed_is_left_alone_and_can_be_attached_to_again() {
        let (mut app, log, _pages) = app_that_brings_back(&[4, 5]);
        press(&mut app, CMD, "w");
        press(&mut app, CMD, "w");
        for nth in [0, 1] {
            let (pane, _) = log.borrow().opened[nth];
            end_session(&mut app, pane, lost(true));
        }
        press(&mut app, CMD_SHIFT, "t");
        press_enter(&mut app);
        assert_eq!(last_start(&log), Some(Start::Attach(4)));
        drop(app.into_terminals());
        assert!(log.borrow().destroyed.is_empty());
    }

    #[test]
    fn what_a_session_reports_while_it_is_closed_counts_once_it_is_back() {
        let (mut app, log, _pages) = app_that_brings_back(&[4]);
        let (pane, _) = log.borrow().opened[0];
        report_status(&mut app, &log, "blocked");
        press(&mut app, CMD, "w");
        report_cwd(&mut app, &log, "file:///srv/work");
        app.handle(AppEvent::Cwd(CwdChange {
            session: 4,
            cwd: None,
        }));
        end_session(&mut app, pane, lost(false));
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(shown_state(&mut app), None);
        press_enter(&mut app);
        assert_eq!(last_start(&log), Some(create_in("/srv/work")));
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
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(shown_sessions(&app), [Some(4)]);
    }

    #[test]
    fn a_command_closed_after_it_ended_comes_back_with_everything_it_printed() {
        for read_before_it_is_closed in [true, false] {
            let (mut app, log, pane) = app_after_a_command();
            app.settings.bring_back_within = MINUTE;
            if read_before_it_is_closed {
                history_kept(&mut app, pane, 5, Ok(()));
            }
            press(&mut app, CMD, "w");
            history_kept(&mut app, pane, 5, Ok(()));
            assert_eq!(log.borrow().taken_up, vec![5]);
            assert_eq!(log.borrow().destroyed, vec![5]);
            press(&mut app, CMD_SHIFT, "t");
            assert_eq!(app.strip().focused().and_then(Pane::id), Some(pane));
            let told = told(&app).unwrap();
            assert!(told.contains("its command ended"), "{told}");
        }
    }

    #[test]
    fn a_terminal_closed_after_it_lost_its_session_can_be_brought_back_to_attach_again() {
        let (mut app, log, _pages) = app_that_brings_back(&[4]);
        let (pane, _) = log.borrow().opened[0];
        end_session(&mut app, pane, lost(true));
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[1], (pane, Start::Attach(4)));
    }

    #[test]
    fn a_column_that_cannot_be_brought_back_can_be_tried_again() {
        let (mut app, _log, pages) = app_that_brings_back(&[]);
        open_page(&mut app);
        *page_states(&pages)[0].url.borrow_mut() = Some(home());
        press(&mut app, CMD, "w");
        pages.borrow_mut().refuse_next_open = true;
        let input = KeyInput {
            modifiers: CMD_SHIFT,
            ..typed("t")
        };
        assert_eq!(
            app.key(Some(chord(CMD_SHIFT, "t")), &stroke(input)).err(),
            Some(KeyFailed::Page(NoPage))
        );
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(pages.borrow().opened[1].1, home());
        assert_eq!(app.strip().len(), 3);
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
    fn a_page_that_closes_itself_hands_the_focus_to_its_opener_whatever_had_it_in_between() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        let (opener, requested) = open_page_with_a_requested_one(&mut app, &pages);
        let terminal = pane_ids(&app)[0];
        app.focus_pane(terminal);
        app.focus_pane(requested);
        app.handle(AppEvent::PageClosed { pane: requested });
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(opener));
    }

    #[test]
    fn a_page_that_closes_itself_after_its_opener_hands_the_focus_to_the_column_that_had_it() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        let (opener, requested) = open_page_with_a_requested_one(&mut app, &pages);
        open_page(&mut app);
        let terminal = pane_ids(&app)[0];
        app.handle(AppEvent::PageClosed { pane: opener });
        app.focus_pane(terminal);
        app.focus_pane(requested);
        app.handle(AppEvent::PageClosed { pane: requested });
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(terminal));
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
