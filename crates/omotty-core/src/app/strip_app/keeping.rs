//! Keeping the columns for the next start, and opening them again from what was kept.

use std::fmt;

use super::{PaneOf, StripApp};
use crate::app::closed_columns::Place;
use crate::app::drop_down::Slot;
use crate::app::page_control::{PageControl, blank};
use crate::app::pane::Pane;
use crate::app::restore::{Opening, PageAgain};
use crate::domain::strip::{Column, Strip};
use crate::port::clipboard::Clipboard;
use crate::port::pages::{Pages, Url};
use crate::port::strip_store::{SavedPage, SavedPane, SavedStrip, SavedTerminal, StripStore};
use crate::port::terminals::{Start, Terminals};

/// Has a store keep the columns, asking it no more often than they change.
pub(super) struct Keeper {
    store: Box<dyn StripStore>,
    /// What the store was asked to keep last.
    asked: Option<SavedStrip>,
    /// Whether the store refused that.
    refused: bool,
}

impl Keeper {
    /// A keeper that has asked `store` for nothing yet.
    pub(super) fn over(store: Box<dyn StripStore>) -> Self {
        Self {
            store,
            asked: None,
            refused: false,
        }
    }

    /// Has the store keep `strip`, unless that is what it was asked to keep last.
    ///
    /// # Errors
    /// Fails with a reason for the user to read when the store refuses, and says so once until it works again.
    fn keep(&mut self, strip: SavedStrip) -> Result<(), String> {
        if self.asked.as_ref() == Some(&strip) {
            return Ok(());
        }
        let kept = self.store.keep(&strip);
        // Also after a refusal, so that the same columns are not tried again on every event.
        self.asked = Some(strip);
        let refused_before = std::mem::replace(&mut self.refused, kept.is_err());
        if refused_before { Ok(()) } else { kept }
    }

    /// Has the next [`Self::keep`] ask the store again for what it refused.
    fn forget_refused(&mut self) {
        if self.refused {
            self.asked = None;
        }
    }
}

/// A page that could not be opened again when the window started, kept for the next start to try.
pub(super) struct Unopened {
    page: PageAgain,
    /// Where its column would be.
    place: Place,
}

impl Unopened {
    /// What it takes to show the page again.
    fn saved(&self) -> Column<SavedPane> {
        let PageAgain { url, held_back } = self.page.clone();
        Column {
            item: SavedPane::Page(SavedPage {
                url,
                settled: !held_back,
            }),
            share: self.place.share,
        }
    }
}

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Opens the columns of `strip` in place of those there are, telling which could not be opened.
    pub(super) fn restore(&mut self, strip: Strip<Opening>) -> Result<Vec<String>, T::Error>
    where
        P::Error: fmt::Display,
    {
        let mut problems = Vec::new();
        let mut opened = Vec::new();
        let mut focused = 0;
        let was_focused = strip.focused_index();
        for (index, Column { item, share }) in strip.into_columns().into_iter().enumerate() {
            let item = match item {
                Opening::Dashboard => Pane::Dashboard,
                Opening::Session(terminal) => self.attach_again(terminal)?,
                Opening::Offer(terminal) => self.offer_again(terminal)?,
                Opening::Shell(directory) => {
                    let cwd = directory.or_else(|| self.here.home.clone());
                    self.terminal(Start::Create { cwd })?
                }
                Opening::Page(page) => match self.open_again(page.clone()) {
                    Ok(page) => page,
                    // The window is of use without the page.
                    Err(err) => {
                        let url = &page.url;
                        problems.push(format!("{url} could not be opened again: {err:#}"));
                        let place = Place::after(&opened, share, Pane::id);
                        self.unopened.push(Unopened { page, place });
                        continue;
                    }
                },
            };
            if index <= was_focused {
                focused = opened.len();
            }
            opened.push(Column { item, share });
        }
        *self.workspace.strip_mut() = Strip::of(opened, focused);
        Ok(problems)
    }

    /// Has the columns kept for the next start as they are now, unless they are kept like that already.
    ///
    /// # Errors
    /// Fails with a reason for the user to read when they cannot be kept, and says so once until it works again.
    pub fn keep_columns(&mut self) -> Result<(), String> {
        self.give_up_reopened();
        self.keeper.keep(self.saved_strip())
    }

    /// Does as [`Self::keep_columns`] does for a window about to close, once more for columns that could not be kept before.
    ///
    /// # Errors
    /// Fails as [`Self::keep_columns`] does.
    pub fn keep_columns_at_last(&mut self) -> Result<(), String> {
        self.keeper.forget_refused();
        self.keep_columns()
    }

    /// Forgets the pages that could not be opened again whose address the user has opened by now.
    fn give_up_reopened(&mut self) {
        let strip = self.workspace.strip();
        let is_open = |url: &Url| {
            strip.items().any(|pane| match pane {
                Pane::Page { view, control, .. } => {
                    control.address(view.as_ref()).as_ref() == Some(url)
                }
                Pane::Terminal { .. } | Pane::Dashboard => false,
            })
        };
        self.unopened
            .retain(|unopened| !is_open(&unopened.page.url));
    }

    /// The columns as they are now, without those of which nothing is known yet to come back to, but with the pages that could not be opened again.
    fn saved_strip(&self) -> SavedStrip {
        let strip = self.workspace.strip();
        let mut columns = Vec::new();
        let mut focused = None;
        for (index, column) in strip.columns().iter().enumerate() {
            columns.extend(self.unopened_at(index));
            let Some(item) = self.saved(&column.item) else {
                continue;
            };
            // The first one after it when none up to the focused column is kept, rather than whatever comes first, which may be a page that could not be opened.
            if index <= strip.focused_index() || focused.is_none() {
                focused = Some(columns.len());
            }
            columns.push(Column {
                item,
                share: column.share,
            });
        }
        columns.extend(self.unopened_at(strip.len()));
        let over = self.workspace.drop_down().held(Slot::Shell);
        SavedStrip {
            columns,
            focused: focused.unwrap_or(0),
            drop_down: over.and_then(|pane| self.saved_terminal(pane)),
            closing: self.saved_closed_terminals(),
        }
    }

    /// The pages that could not be opened again and belong before the column at `index` of the strip, or after all of them.
    fn unopened_at(&self, index: usize) -> impl Iterator<Item = Column<SavedPane>> {
        let strip = self.workspace.strip();
        let belongs = move |place: Place| place.index_in(strip, Pane::id).min(strip.len()) == index;
        self.unopened
            .iter()
            .filter(move |unopened| belongs(unopened.place))
            .map(Unopened::saved)
    }

    /// Shows the session of `saved` again.
    pub(super) fn attach_again(&mut self, saved: SavedTerminal) -> Result<PaneOf<T, P>, T::Error> {
        let mut terminal = self.terminal(Start::Attach(saved.session))?;
        if let Pane::Terminal { origin, .. } = &mut terminal {
            origin.command = saved.command;
            origin.directory = saved.directory;
        }
        Ok(terminal)
    }

    /// Offers to run the command of `saved` again, whose session the daemon did not have when the window started.
    // Asks for the session all the same, because a terminal opens on nothing else, and the refusal has it offer the command as when a session is lost while the window is open.
    fn offer_again(&mut self, saved: SavedTerminal) -> Result<PaneOf<T, P>, T::Error> {
        let mut terminal = self.attach_again(saved)?;
        if let Pane::Terminal { origin, .. } = &mut terminal {
            origin.gone_before = true;
        }
        Ok(terminal)
    }

    /// Opens `page` again, loading it anew unless it is held back.
    pub(super) fn open_again(&mut self, page: PageAgain) -> Result<PaneOf<T, P>, P::Error> {
        let PageAgain { url, held_back } = page;
        let id = self.ids.allocate();
        let shown = if held_back { blank() } else { url.clone() };
        let mut opened = Pane::page(id, self.pages.open(id, shown)?, None);
        if let Pane::Page { control, .. } = &mut opened
            && held_back
        {
            **control = PageControl::holding_back(url);
        }
        Ok(opened)
    }

    /// What it takes to show `pane` again, or `None` while that is not known yet and once there is nothing to show.
    fn saved(&self, pane: &PaneOf<T, P>) -> Option<SavedPane> {
        match pane {
            Pane::Terminal { .. } => self.saved_terminal(pane).map(SavedPane::Terminal),
            Pane::Page {
                view,
                control,
                settling,
                ..
            } => {
                let url = control.address(view.as_ref())?;
                let settled = settling.is_settled_at(&url);
                Some(SavedPane::Page(SavedPage { url, settled }))
            }
            Pane::Dashboard => Some(SavedPane::Dashboard),
        }
    }

    /// What it takes to show the terminal in `pane` again, or `None` as for [`Self::saved`] and for any other pane.
    pub(super) fn saved_terminal(&self, pane: &PaneOf<T, P>) -> Option<SavedTerminal> {
        let Pane::Terminal { origin, .. } = pane else {
            return None;
        };
        if origin.ended {
            return None;
        }
        Some(SavedTerminal {
            session: pane.session()?,
            command: origin.command.clone(),
            directory: match origin.command {
                // It runs again where it was started, wherever it went from there.
                Some(_) => origin.directory.clone(),
                None => self.directory(pane),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::Instant;

    use crate::app::fake_clipboard::FakeClipboard;
    use crate::app::fake_page::{Call, FakePages, NoPage, PageLog};
    use crate::app::fake_strip_store::{FakeStripStore, StoreLog, left_behind};
    use crate::app::page_control::blank;
    use crate::app::pane::Pane;
    use crate::app::strip_app::rig::{
        ALT, ALT_SHIFT, App, CMD, CMD_SHIFT, FakeTerminals, Log, MINUTE, Refused, Shared, app_with,
        ask, create_in, desktop, end_session, enter, here, hold, hold_enter, home, lost, open_page,
        page_states, press, press_enter, report_cwd, run_make, settings, shown_sessions, starts,
        stroke, told,
    };
    use crate::app::strip_app::{KeyFailed, Past, StripApp};
    use crate::domain::parked_sessions::ListedSession;
    use crate::domain::parked_sessions::tests::listed;
    use crate::domain::strip::{Column, Share};
    use crate::domain::strip_keys::Modifiers;
    use crate::port::column_request::Wanted;
    use crate::port::event::AppEvent;
    use crate::port::pages::Url;
    use crate::port::strip_store::{Recalled, SavedPage, SavedPane, SavedStrip, SavedTerminal};
    use crate::port::terminals::{SessionEnd, Start};

    #[test]
    fn with_no_parked_session_one_new_terminal_opens_after_the_dashboard() {
        let (app, log) = app_with(&[]);
        assert_eq!(app.strip().len(), 2);
        assert_eq!(starts(&log), vec![create_in("/home/me")]);
    }

    #[test]
    fn parked_sessions_are_attached_in_order() {
        let (app, log) = app_with(&[7, 9]);
        assert_eq!(app.strip().len(), 3);
        assert_eq!(starts(&log), vec![Start::Attach(7), Start::Attach(9)]);
    }

    #[test]
    fn a_terminal_that_fails_to_open_at_start_fails_the_start() {
        let log = Rc::new(RefCell::new(Log {
            refuse_next_open: true,
            ..Log::default()
        }));
        let pages = Rc::new(RefCell::new(PageLog::default()));
        let started = StripApp::start(
            FakeTerminals(log),
            FakePages(pages),
            FakeClipboard(Rc::default()),
            desktop(),
            settings(),
            here(),
            left_behind(&[]),
        );
        assert!(matches!(started, Err(Refused)));
    }

    /// An app started from what `store` recalls and the `parked` sessions, with what the user is told of it.
    fn app_that_recalls(
        store: &Shared<StoreLog>,
        parked: &[u128],
        pages: &Shared<PageLog>,
    ) -> (App, Shared<Log>, Vec<String>) {
        app_from(store, Some(listed(parked)), pages)
    }

    /// The same, started with the `sessions` the daemon has, if it could be asked.
    fn app_from(
        store: &Shared<StoreLog>,
        sessions: Option<Vec<ListedSession>>,
        pages: &Shared<PageLog>,
    ) -> (App, Shared<Log>, Vec<String>) {
        let log: Shared<Log> = Rc::default();
        let (app, problems) = StripApp::start(
            FakeTerminals(Rc::clone(&log)),
            FakePages(Rc::clone(pages)),
            FakeClipboard(Rc::default()),
            desktop(),
            settings(),
            here(),
            Past {
                store: Box::new(FakeStripStore(Rc::clone(store))),
                sessions,
            },
        )
        .unwrap_or_else(|_| panic!("the fake opens every terminal"));
        (app, log, problems)
    }

    /// Everything `store` was asked to keep, which it then recalls.
    fn close_window(store: &Shared<StoreLog>) -> SavedStrip {
        let mut store = store.borrow_mut();
        let last = store.kept.pop().expect("nothing was kept");
        store.recalled = Recalled {
            strips: vec![last.clone()],
            ..Recalled::default()
        };
        store.kept.clear();
        last
    }

    /// What `store` was asked to keep last.
    fn last_kept(store: &Shared<StoreLog>) -> SavedStrip {
        let kept = store.borrow().kept.last().cloned();
        kept.expect("nothing was kept")
    }

    #[test]
    fn a_window_comes_back_as_it_was_left() {
        let store: Shared<StoreLog> = Rc::default();
        let pages = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[1, 2], &pages);
        open_page(&mut app);
        press(&mut app, ALT_SHIFT, "h");
        press(&mut app, ALT, "f");
        press(&mut app, ALT, "1");
        app.settle_all_pages();
        app.keep_columns().unwrap();
        let left = close_window(&store);
        let (mut again, log, problems) = app_that_recalls(&store, &[1, 2], &pages);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(starts(&log), [Start::Attach(1), Start::Attach(2)]);
        assert_eq!(pages.borrow().opened[1].1, home());
        assert_eq!(again.strip().focused_index(), 1);
        assert_eq!(again.strip().columns()[2].share, Share::TwoThirds);
        again.settle_all_pages();
        again.keep_columns().unwrap();
        assert_eq!(last_kept(&store), left);
    }

    #[test]
    fn columns_are_kept_when_they_change_and_not_otherwise() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[1, 2], &Rc::default());
        app.keep_columns().unwrap();
        press(&mut app, Modifiers::default(), "a");
        app.keep_columns().unwrap();
        assert_eq!(store.borrow().kept.len(), 1);
        press(&mut app, ALT, "h");
        app.keep_columns().unwrap();
        assert_eq!(store.borrow().kept.len(), 2);
        assert_eq!(last_kept(&store).focused, 1);
    }

    #[test]
    fn a_column_the_daemon_has_not_answered_for_is_kept_once_it_has() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, log, _) = app_that_recalls(&store, &[], &Rc::default());
        app.keep_columns().unwrap();
        assert_eq!(last_kept(&store).columns.len(), 1);
        assert_eq!(last_kept(&store).focused, 0);
        log.borrow().sessions[0].set(Some(9));
        app.keep_columns().unwrap();
        let shell = SavedPane::Terminal(SavedTerminal {
            directory: Some(PathBuf::from("/home/me")),
            ..SavedTerminal::of(9)
        });
        assert_eq!(last_kept(&store).columns[1].item, shell);
        assert_eq!(last_kept(&store).focused, 1);
    }

    #[test]
    fn the_terminal_over_the_columns_comes_back_out_of_sight() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, log, _) = app_that_recalls(&store, &[4], &Rc::default());
        press(&mut app, ALT, "t");
        log.borrow().sessions[1].set(Some(7));
        app.keep_columns().unwrap();
        let left = close_window(&store);
        let (mut again, log, _) = app_that_recalls(&store, &[4, 7], &Rc::default());
        assert_eq!(starts(&log), [Start::Attach(4), Start::Attach(7)]);
        assert_eq!(again.strip().len(), 2);
        assert!(again.drop_down().is_none());
        again.keep_columns().unwrap();
        assert_eq!(last_kept(&store), left);
        press(&mut again, ALT, "t");
        assert_eq!(again.drop_down().and_then(Pane::session), Some(7));
    }

    #[test]
    fn a_closed_terminal_is_kept_as_about_to_end_until_it_has() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[1, 2], &Rc::default());
        app.settings.bring_back_within = MINUTE;
        press(&mut app, CMD, "w");
        app.keep_columns().unwrap();
        assert_eq!(last_kept(&store).closing, [SavedTerminal::of(2)]);
        let start = Instant::now();
        app.end_closed(start);
        app.end_closed(start + MINUTE);
        app.keep_columns().unwrap();
        assert_eq!(last_kept(&store).closing, []);
    }

    #[test]
    fn a_command_closed_just_before_a_crash_comes_back_as_that_command() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, log, _) = app_that_recalls(&store, &[4], &Rc::default());
        app.settings.bring_back_within = MINUTE;
        ask(&mut app, 4, Wanted::Terminal(run_make()));
        log.borrow().sessions[1].set(Some(5));
        press(&mut app, ALT, "l");
        press(&mut app, CMD, "w");
        app.keep_columns().unwrap();
        close_window(&store);
        let (mut app, log, _) = app_that_recalls(&store, &[4, 5], &Rc::default());
        assert_eq!(starts(&log), [Start::Attach(4), Start::Attach(5)]);
        let (pane, _) = log.borrow().opened[1];
        end_session(&mut app, pane, lost(false));
        press(&mut app, ALT, "l");
        let told = told(&app).unwrap();
        assert!(told.starts_with("the session is gone: why"), "{told}");
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[2], (pane, run_make()));
    }

    #[test]
    fn a_terminal_closed_after_it_lost_its_session_is_not_kept_as_about_to_end() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, log, _) = app_that_recalls(&store, &[1, 2], &Rc::default());
        app.settings.bring_back_within = MINUTE;
        let (pane, _) = log.borrow().opened[1];
        end_session(&mut app, pane, lost(true));
        press(&mut app, CMD, "w");
        app.keep_columns().unwrap();
        assert_eq!(last_kept(&store).closing, []);
    }

    #[test]
    fn a_command_that_ended_is_not_kept_and_one_still_running_is() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, log, _) = app_that_recalls(&store, &[4], &Rc::default());
        ask(&mut app, 4, Wanted::Terminal(run_make()));
        log.borrow().sessions[1].set(Some(5));
        app.keep_columns().unwrap();
        let Start::Run { command, .. } = run_make() else {
            panic!("it runs a command");
        };
        let running = SavedPane::Terminal(SavedTerminal {
            session: 5,
            command: Some(command),
            directory: Some(PathBuf::from("/srv")),
        });
        assert_eq!(last_kept(&store).columns[2].item, running);
        let (pane, _) = log.borrow().opened[1];
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        app.keep_columns().unwrap();
        assert_eq!(last_kept(&store).columns.len(), 2);
    }

    #[test]
    fn after_the_daemon_restarted_shells_start_where_they_were_and_a_command_is_offered() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, log, _) = app_that_recalls(&store, &[4], &Rc::default());
        report_cwd(&mut app, &log, "file:///srv/work");
        ask(&mut app, 4, Wanted::Terminal(run_make()));
        log.borrow().sessions[1].set(Some(5));
        app.keep_columns().unwrap();
        close_window(&store);
        let (mut app, log, _) = app_that_recalls(&store, &[], &Rc::default());
        assert_eq!(starts(&log), [create_in("/srv/work"), Start::Attach(5)]);
        assert_eq!(app.strip().focused_index(), 1);
        let (command, _) = log.borrow().opened[1];
        end_session(&mut app, command, lost(false));
        press(&mut app, ALT, "l");
        assert_eq!(
            told(&app).as_deref(),
            Some(
                "the session is gone: the command ended, or the daemon did · Enter runs make again · Escape starts a new shell"
            )
        );
        app.keep_columns().unwrap();
        let kept = last_kept(&store).columns.last().unwrap().item.clone();
        assert!(matches!(kept, SavedPane::Terminal(terminal) if terminal.command.is_some()));
        press_enter(&mut app);
        assert_eq!(log.borrow().opened[2], (command, run_make()));
        end_session(&mut app, command, lost(false));
        let told = told(&app).unwrap();
        assert!(told.starts_with("the session is gone: why"), "{told}");
    }

    /// The page kept last in `store`, and whether it had settled.
    fn kept_page(store: &Shared<StoreLog>) -> (String, bool) {
        let mut columns = last_kept(store).columns.into_iter();
        let page = columns.find_map(|column| match column.item {
            SavedPane::Page(page) => Some((page.url.to_string(), page.settled)),
            _ => None,
        });
        page.expect("no page was kept")
    }

    /// An app started after a crash that a page at the home address had not settled before, with that page focused.
    fn app_after_a_crash() -> (App, Shared<StoreLog>, Shared<PageLog>) {
        let store: Shared<StoreLog> = Rc::default();
        let pages: Shared<PageLog> = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[1], &pages);
        open_page(&mut app);
        app.settle_pages(Instant::now());
        app.keep_columns().unwrap();
        close_window(&store);
        let (app, _, _) = app_that_recalls(&store, &[1], &pages);
        (app, store, pages)
    }

    /// What the user is told over the focused page.
    fn told_of_page(app: &App) -> Option<String> {
        match app.strip().focused() {
            Some(Pane::Page { control, .. }) => control.notice(),
            _ => panic!("no page is focused"),
        }
    }

    #[test]
    fn a_page_that_was_loading_when_omotty_ended_is_loaded_only_when_asked_for() {
        let (mut app, store, pages) = app_after_a_crash();
        assert_eq!(pages.borrow().opened[1].1, blank());
        assert_eq!(
            told_of_page(&app).as_deref(),
            Some("omotty ended while https://example.test/ was loading · Enter loads it")
        );
        *page_states(&pages)[1].title.borrow_mut() = Some("blank".to_owned());
        press(&mut app, ALT, "g");
        assert_eq!(
            app.finder().unwrap().matches()[1].name,
            "https://example.test/"
        );
        app.dismiss_finder();
        assert_eq!(app.title(), "https://example.test/");
        press(&mut app, Modifiers::default(), "x");
        assert!(told_of_page(&app).is_some());
        pages.borrow_mut().calls.clear();
        let columns = app.strip().len();
        press_enter(&mut app);
        hold_enter(&mut app);
        assert_eq!(pages.borrow().opened.len(), 3);
        assert_eq!(pages.borrow().opened[2].1, home());
        assert_eq!(pages.borrow().calls, []);
        assert_eq!(told_of_page(&app), None);
        assert_eq!(app.strip().len(), columns);
        app.settle_pages(Instant::now());
        app.keep_columns().unwrap();
        assert_eq!(kept_page(&store), (home().to_string(), false));
    }

    #[test]
    fn the_blank_page_is_closed_once_the_one_held_back_is_asked_for() {
        let (mut app, _store, pages) = app_after_a_crash();
        let (blank, _) = pages.borrow().opened[1].clone();
        press_enter(&mut app);
        assert_eq!(pages.borrow().closed, [blank]);
        let columns = app.strip().len();
        app.handle(AppEvent::PageClosed { pane: blank });
        assert_eq!(app.strip().len(), columns);
        assert_eq!(told_of_page(&app), None);
    }

    #[test]
    fn a_page_held_back_that_cannot_be_opened_stays_so() {
        let (mut app, _store, pages) = app_after_a_crash();
        let refuse = || pages.borrow_mut().refuse_next_open = true;
        let held_back = told_of_page(&app);
        refuse();
        let failed = app.key(None, &stroke(enter()));
        assert_eq!(failed, Err(KeyFailed::Page(NoPage)));
        hold_enter(&mut app);
        assert_eq!(told_of_page(&app), held_back);
        press(&mut app, Modifiers::default(), "o");
        *app.prompt_mut().unwrap() = "https://other.test/".to_owned();
        refuse();
        app.submit_prompt();
        app.notice_mut().keep_up(Instant::now());
        assert_eq!(
            app.notice().text(),
            Some("the page could not be opened: no page")
        );
        assert_eq!(told_of_page(&app), held_back);
        assert_eq!(pages.borrow().opened.len(), 2);
        assert_eq!(pages.borrow().closed, []);
    }

    #[test]
    fn reloading_a_page_held_back_loads_it() {
        let (mut app, _store, pages) = app_after_a_crash();
        press(&mut app, Modifiers::default(), "r");
        hold(&mut app, Modifiers::default(), "r");
        assert_eq!(pages.borrow().opened.len(), 3);
        assert_eq!(pages.borrow().opened[2].1, home());
        assert_eq!(pages.borrow().calls, []);
        assert_eq!(told_of_page(&app), None);
        press(&mut app, Modifiers::default(), "r");
        assert_eq!(pages.borrow().calls, [Call::Reload]);
    }

    #[test]
    fn a_page_held_back_stays_so_until_it_was_loaded_and_settled() {
        let (mut app, store, pages) = app_after_a_crash();
        let start = Instant::now();
        app.settle_pages(start);
        app.settle_pages(start + MINUTE);
        app.settle_all_pages();
        app.keep_columns().unwrap();
        assert_eq!(kept_page(&store), (home().to_string(), false));
        press_enter(&mut app);
        app.settle_pages(start);
        app.keep_columns().unwrap();
        assert_eq!(kept_page(&store), (home().to_string(), false));
        app.settle_pages(start + MINUTE);
        app.keep_columns().unwrap();
        assert_eq!(kept_page(&store), (home().to_string(), true));
        close_window(&store);
        let _ = app_that_recalls(&store, &[1], &pages);
        assert_eq!(pages.borrow().opened[3].1, home());
    }

    #[test]
    fn a_page_asked_for_is_settled_when_omotty_ends_in_good_order_before_it_arrives() {
        let (mut app, store, pages) = app_after_a_crash();
        press_enter(&mut app);
        let page = page_states(&pages).remove(2);
        page.waiting.set(true);
        app.settle_all_pages();
        app.keep_columns().unwrap();
        assert_eq!(kept_page(&store), (home().to_string(), true));
    }

    #[test]
    fn a_page_held_back_gives_way_to_another_address() {
        let (mut app, store, pages) = app_after_a_crash();
        press(&mut app, Modifiers::default(), "o");
        let prompt = app.prompt_mut().unwrap();
        assert_eq!(*prompt, home().to_string());
        *prompt = "https://other.test/".to_owned();
        app.submit_prompt();
        assert_eq!(told_of_page(&app), None);
        let there = Url::parse("https://other.test/").unwrap();
        assert_eq!(pages.borrow().opened[2].1, there);
        app.settle_pages(Instant::now());
        app.keep_columns().unwrap();
        assert_eq!(kept_page(&store), (there.to_string(), false));
    }

    #[test]
    fn a_blank_page_held_back_can_be_loaded_like_any_other() {
        let store: Shared<StoreLog> = Rc::default();
        store.borrow_mut().recalled.strips = vec![SavedStrip {
            columns: vec![Column {
                item: SavedPane::Page(SavedPage {
                    url: blank(),
                    settled: false,
                }),
                share: Share::Half,
            }],
            ..SavedStrip::default()
        }];
        let pages = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[], &pages);
        press_enter(&mut app);
        app.settle_pages(Instant::now());
        assert!(app.pages_settle_at().is_some());
    }

    #[test]
    fn a_page_closed_while_it_is_held_back_comes_back_held_back() {
        let (mut app, _store, pages) = app_after_a_crash();
        app.settings.bring_back_within = MINUTE;
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(pages.borrow().opened[2].1, blank());
        assert!(told_of_page(&app).is_some());
    }

    #[test]
    fn a_page_closed_while_it_was_loading_is_loaded_when_it_comes_back() {
        let (mut app, _store, pages) = app_after_a_crash();
        app.settings.bring_back_within = MINUTE;
        press_enter(&mut app);
        press(&mut app, CMD, "w");
        press(&mut app, CMD_SHIFT, "t");
        assert_eq!(pages.borrow().opened[3].1, home());
        assert_eq!(told_of_page(&app), None);
    }

    #[test]
    fn a_store_that_fails_is_told_of_once_until_it_works_again() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[1, 2], &Rc::default());
        let mut keep_after = |key: &str, refusal: Option<&str>| {
            store.borrow_mut().refusal = refusal.map(str::to_owned);
            press(&mut app, ALT, key);
            app.keep_columns()
        };
        assert_eq!(keep_after("1", Some("full")), Err("full".to_owned()));
        assert_eq!(keep_after("2", Some("full")), Ok(()));
        assert_eq!(keep_after("1", None), Ok(()));
        assert_eq!(keep_after("2", Some("full")), Err("full".to_owned()));
    }

    #[test]
    fn columns_the_store_refused_are_tried_once_more_when_the_window_closes() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[1, 2], &Rc::default());
        press(&mut app, ALT, "1");
        store.borrow_mut().refusal = Some("full".to_owned());
        assert_eq!(app.keep_columns(), Err("full".to_owned()));
        store.borrow_mut().refusal = None;
        store.borrow_mut().kept.clear();
        assert_eq!(app.keep_columns(), Ok(()));
        assert_eq!(store.borrow().kept, []);
        assert_eq!(app.keep_columns_at_last(), Ok(()));
        assert_eq!(last_kept(&store).focused, 1);
    }

    #[test]
    fn columns_already_kept_are_not_kept_again_when_the_window_closes() {
        let store: Shared<StoreLog> = Rc::default();
        let (mut app, _, _) = app_that_recalls(&store, &[1, 2], &Rc::default());
        store.borrow_mut().kept.clear();
        assert_eq!(app.keep_columns_at_last(), Ok(()));
        assert_eq!(store.borrow().kept, []);
    }

    /// A store that recalls a window of a page that had settled and the terminal of session 1.
    fn store_with_a_settled_page() -> Shared<StoreLog> {
        let page = SavedPane::Page(SavedPage {
            url: home(),
            settled: true,
        });
        let half = |item| Column {
            item,
            share: Share::Half,
        };
        let store: Shared<StoreLog> = Rc::default();
        store.borrow_mut().recalled.strips = vec![SavedStrip {
            columns: vec![half(page), half(SavedPane::attached_to(1))],
            ..SavedStrip::default()
        }];
        store
    }

    #[test]
    fn a_page_is_kept_as_unsettled_before_the_start_that_loads_it_is_over() {
        let store = store_with_a_settled_page();
        let _ = app_that_recalls(&store, &[1], &Rc::default());
        assert_eq!(kept_page(&store), (home().to_string(), false));
    }

    #[test]
    fn a_start_that_cannot_ask_for_the_sessions_keeps_the_terminals_it_recalled() {
        let store = store_with_a_settled_page();
        let _ = app_from(&store, None, &Rc::default());
        let sessions: Vec<u128> = last_kept(&store).sessions().collect();
        assert_eq!(sessions, [1]);
    }

    #[test]
    fn a_window_whose_columns_cannot_be_kept_starts_all_the_same_and_says_so_once() {
        let store = store_with_a_settled_page();
        store.borrow_mut().refusal = Some("full".to_owned());
        let (mut app, _, problems) = app_that_recalls(&store, &[1], &Rc::default());
        assert_eq!(problems, ["full"]);
        assert_eq!(shown_sessions(&app), [Some(1)]);
        assert_eq!(app.keep_columns(), Ok(()));
    }

    #[test]
    fn a_page_that_cannot_come_back_is_told_of_and_does_not_keep_the_window_from_starting() {
        let store: Shared<StoreLog> = Rc::default();
        let half = |item| Column {
            item,
            share: Share::Half,
        };
        store.borrow_mut().recalled = Recalled {
            strips: vec![SavedStrip {
                columns: vec![
                    half(SavedPane::Dashboard),
                    half(SavedPane::Page(SavedPage {
                        url: home(),
                        settled: true,
                    })),
                    half(SavedPane::attached_to(1)),
                ],
                focused: 2,
                ..SavedStrip::default()
            }],
            problems: vec!["torn".to_owned()],
            ..Recalled::default()
        };
        let pages: Shared<PageLog> = Rc::default();
        pages.borrow_mut().refuse_next_open = true;
        let (app, _, problems) = app_that_recalls(&store, &[1], &pages);
        assert_eq!(shown_sessions(&app), [Some(1)]);
        assert_eq!(app.strip().focused_index(), 1);
        assert_eq!(problems.len(), 2);
        assert_eq!(problems[0], "torn");
        assert!(problems[1].starts_with("https://example.test/ could not be opened again"));
    }

    /// A store that recalls a window of `pages`, given with whether they had settled, between the dashboard and the terminal of session 1.
    fn store_with_pages(pages: &[(&str, bool)]) -> Shared<StoreLog> {
        let page = |&(address, settled): &(&str, bool)| Column {
            item: SavedPane::Page(SavedPage {
                url: Url::parse(address).unwrap(),
                settled,
            }),
            share: Share::OneThird,
        };
        let half = |item| Column {
            item,
            share: Share::Half,
        };
        let mut columns = vec![half(SavedPane::Dashboard)];
        columns.extend(pages.iter().map(page));
        columns.push(half(SavedPane::attached_to(1)));
        let store: Shared<StoreLog> = Rc::default();
        store.borrow_mut().recalled.strips = vec![SavedStrip {
            columns,
            ..SavedStrip::default()
        }];
        store
    }

    /// An app started from what `store` recalls, whose first page cannot be opened.
    fn app_missing_a_page(store: &Shared<StoreLog>) -> (App, Shared<PageLog>) {
        let pages: Shared<PageLog> = Rc::default();
        pages.borrow_mut().refuse_next_open = true;
        let (app, _, _) = app_that_recalls(store, &[1], &pages);
        (app, pages)
    }

    /// The addresses of the pages `store` was asked to keep last.
    fn kept_addresses(store: &Shared<StoreLog>) -> Vec<String> {
        let columns = last_kept(store).columns.into_iter();
        columns
            .filter_map(|column| match column.item {
                SavedPane::Page(page) => Some(page.url.to_string()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_page_that_cannot_come_back_is_kept_where_it_was_for_the_next_start() {
        let store = store_with_pages(&[("https://a.test/", true), ("https://b.test/", true)]);
        let left = store.borrow().recalled.strips[0].columns.clone();
        let (mut app, _) = app_missing_a_page(&store);
        app.settle_all_pages();
        app.keep_columns().unwrap();
        assert_eq!(last_kept(&store).columns, left);
        close_window(&store);
        let pages: Shared<PageLog> = Rc::default();
        let (_, _, problems) = app_that_recalls(&store, &[1], &pages);
        assert_eq!(problems, Vec::<String>::new());
        let pages = pages.borrow();
        let opened = pages.opened.iter().map(|(_, url)| url.to_string());
        assert_eq!(
            opened.collect::<Vec<_>>(),
            ["https://a.test/", "https://b.test/"]
        );
    }

    #[test]
    fn a_page_that_cannot_come_back_is_still_kept_once_the_columns_changed_and_does_not_take_the_focus()
     {
        let store = store_with_pages(&[("https://a.test/", true)]);
        store.borrow_mut().recalled.strips[0].focused = 2;
        let (mut app, _) = app_missing_a_page(&store);
        press(&mut app, ALT_SHIFT, "h");
        app.keep_columns().unwrap();
        let kept = last_kept(&store);
        assert_eq!(kept.columns[kept.focused].item, SavedPane::attached_to(1));
        assert_eq!(kept.columns.len(), 3);
    }

    #[test]
    fn a_page_that_cannot_come_back_does_not_take_the_focus_from_a_column_that_is_not_kept() {
        let half = |item| Column {
            item,
            share: Share::Half,
        };
        let store = store_with_pages(&[("https://a.test/", true)]);
        let Start::Run { cwd, command } = run_make() else {
            panic!("it runs a command");
        };
        let command = SavedPane::Terminal(SavedTerminal {
            session: 1,
            command: Some(command),
            directory: Some(cwd),
        });
        let page = store.borrow().recalled.strips[0].columns[1].clone();
        store.borrow_mut().recalled.strips = vec![SavedStrip {
            columns: vec![page, half(command), half(SavedPane::Dashboard)],
            focused: 1,
            ..SavedStrip::default()
        }];
        let pages: Shared<PageLog> = Rc::default();
        pages.borrow_mut().refuse_next_open = true;
        let (mut app, log, _) = app_that_recalls(&store, &[1], &pages);
        let (pane, _) = log.borrow().opened[0];
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        app.keep_columns().unwrap();
        let kept = last_kept(&store);
        assert_eq!(kept.columns.len(), 2);
        assert_eq!(kept.columns[kept.focused].item, SavedPane::Dashboard);
    }

    #[test]
    fn a_page_held_back_that_cannot_come_back_is_held_back_at_the_next_start_too() {
        let store = store_with_pages(&[("https://a.test/", false)]);
        let (mut app, _) = app_missing_a_page(&store);
        app.settle_all_pages();
        app.keep_columns().unwrap();
        assert_eq!(kept_page(&store), ("https://a.test/".to_owned(), false));
    }

    #[test]
    fn a_page_that_could_not_come_back_is_given_up_once_the_user_opens_its_address() {
        let store = store_with_pages(&[(home().as_str(), true)]);
        let (mut app, pages) = app_missing_a_page(&store);
        open_page(&mut app);
        app.keep_columns().unwrap();
        assert_eq!(kept_addresses(&store), [home().as_str()]);
        let elsewhere = Url::parse("https://b.test/").unwrap();
        *page_states(&pages)[0].url.borrow_mut() = Some(elsewhere.clone());
        app.keep_columns().unwrap();
        assert_eq!(kept_addresses(&store), [elsewhere.as_str()]);
    }
}
