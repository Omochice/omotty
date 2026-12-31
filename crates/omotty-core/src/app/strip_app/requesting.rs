//! What pages and the programs in terminals ask of the window by themselves.

use std::fmt;
use std::time::Instant;

use super::StripApp;
use super::listening::Listener;
use crate::app::pane::{Origin, Pane};
use crate::domain::display_text;
use crate::domain::pane_id::PaneId;
use crate::port::clipboard::Clipboard;
use crate::port::column_request::{Answer, ColumnRequest, Reply, Wanted};
use crate::port::pages::Pages;
use crate::port::terminals::{Terminal, Terminals};

/// How many of the columns programs asked for may be open at a time.
// Counted over all of them rather than per terminal, because a program can ask for terminals and have each of those ask in turn.
const MOST_REQUESTED: usize = 16;

/// A program that waits to hear which session the terminal it asked for has.
pub(super) struct Waiting {
    /// The column of the terminal.
    pane: PaneId,
    until: Instant,
    reply: Reply,
}

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Puts `text` on the clipboard for the program in the terminal `pane`, where programs may do so.
    ///
    /// A terminal whose column is closed puts nothing there, though its program goes on for as long as it can be brought back.
    pub(super) fn copy_for_program(&mut self, pane: PaneId, text: &str) {
        // Without text there is only what the clipboard holds to lose.
        if self.settings.programs_copy && self.has_pane(pane) && !text.is_empty() {
            // A refusal is not told, as the user pressed no key for it and the program hears of nothing either way.
            let _ = self.clipboard.copy(text);
        }
    }

    /// Opens the page that the page named `opener` asks for in a column after it, focused only when the keys go to `opener` itself.
    ///
    /// A page no longer in the strip, such as one the user closed meanwhile, asks for nothing.
    pub(super) fn open_requested_page(&mut self, opener: PaneId) {
        let asking =
            self.workspace
                .strip()
                .items()
                .enumerate()
                .find_map(|(index, item)| match item {
                    Pane::Page { id, view, .. } if *id == opener => Some((index, view.as_ref())),
                    _ => None,
                });
        let Some((index, page)) = asking else {
            return;
        };
        let id = self.ids.allocate();
        let Some(view) = self.pages.open_requested(id, page) else {
            return;
        };
        let mut opened = Pane::page(id, view, None);
        if let Pane::Page { opener: from, .. } = &mut opened {
            *from = Some(opener);
        }
        let heard = Listener::Pane {
            pane: Some(opener),
            over: None,
        };
        // A page asks whenever its scripts like, so it must not take the keys away from where the user is typing, be that only a prompt over the page.
        let focuses = self.listener() == heard;
        let strip = self.workspace.strip_mut();
        if focuses {
            strip.open(opened);
        } else {
            strip.open_after(index, opened);
        }
        self.follow_focus();
    }

    /// `request` as long as the program still waits for the answer `now`, and otherwise nothing, once the program was told why.
    ///
    /// To be asked right before [`Self::handle`] is handed the request, as that is not told the time.
    pub fn unless_late(&self, request: ColumnRequest, now: Instant) -> Option<ColumnRequest> {
        // A program in a terminal of another window goes on to that one once it hears that the terminal is not here, but not after a refusal.
        let is_here = self.index_of_asker(request.asker).is_some();
        if is_here && request.until <= now {
            let reason = "the window was busy for too long".to_owned();
            request.reply.send(Answer::Failed(reason));
            return None;
        }
        Some(request)
    }

    /// Opens the column a program asks for, and answers it unless that has to wait for [`Self::answer_programs`].
    pub(super) fn column_requested(&mut self, request: ColumnRequest)
    where
        T::Error: fmt::Display,
        P::Error: fmt::Display,
    {
        let ColumnRequest {
            asker,
            wanted,
            until,
            reply,
        } = request;
        let waits = matches!(wanted, Wanted::Terminal(_));
        match self.open_for_program(asker, wanted) {
            Ok(pane) if waits => self.waiting.push(Waiting { pane, until, reply }),
            Ok(_) => reply.send(Answer::Opened { session: None }),
            Err(answer) => reply.send(answer),
        }
    }

    /// Answers the programs whose terminals have started or failed to, and those that wait no longer `now`.
    ///
    /// Called after every event, and again at [`Self::programs_wait_until`].
    // Looked up here rather than told by whatever ends the wait, because a terminal learns its session without an event.
    pub fn answer_programs(&mut self, now: Instant) {
        self.answer_what_is_known();
        for waiting in std::mem::take(&mut self.waiting) {
            if waiting.until <= now {
                waiting.reply.send(Answer::Starting);
            } else {
                self.waiting.push(waiting);
            }
        }
    }

    /// Answers the programs whose terminals have started, failed to or gone.
    // Before a column closes too, as a terminal that started since the last event would count as one that never did once it is gone.
    // And before another session takes the place of one that was lost, as the program would be told of that one.
    pub(super) fn answer_what_is_known(&mut self) {
        for waiting in std::mem::take(&mut self.waiting) {
            match self.start_of(waiting.pane) {
                Some(answer) => waiting.reply.send(answer),
                None => self.waiting.push(waiting),
            }
        }
    }

    /// When [`Self::answer_programs`] has something to do next, if nothing happens before.
    pub fn programs_wait_until(&self) -> Option<Instant> {
        self.waiting.iter().map(|waiting| waiting.until).min()
    }

    /// What became of the start of the terminal named `pane`, or `None` while that is not known.
    fn start_of(&self, pane: PaneId) -> Option<Answer> {
        let terminal = self.workspace.panes().find_map(|item| match item {
            Pane::Terminal {
                id, view, control, ..
            } if *id == pane => Some((view, control)),
            _ => None,
        });
        let Some((view, control)) = terminal else {
            return Some(Answer::Closed);
        };
        // Before what the terminal lost, as a command that has ended already was started too.
        if let Some(session) = view.session() {
            return Some(Answer::Opened {
                session: Some(session),
            });
        }
        control
            .lost()
            .map(|lost| Answer::Failed(lost.reason.clone()))
    }

    /// Opens what a program in the terminal showing `asker` wants in a column after that terminal, leaving the focus where it is.
    ///
    /// Names the column, or hands back what to tell the program when there is none.
    fn open_for_program(&mut self, asker: u128, wanted: Wanted) -> Result<PaneId, Answer>
    where
        T::Error: fmt::Display,
        P::Error: fmt::Display,
    {
        let index = self.index_of_asker(asker).ok_or(Answer::NotHere)?;
        let strip = self.workspace.strip();
        self.requested
            .retain(|pane| strip.items().any(|item| item.id() == Some(*pane)));
        if self.requested.len() >= MOST_REQUESTED {
            return Err(Answer::TooMany);
        }
        let id = self.ids.allocate();
        let opened = match wanted {
            Wanted::Page(url) => match self.pages.open(id, url) {
                Ok(view) => Pane::page(id, view, Some(self.asker_notice(asker))),
                Err(err) => return Err(Answer::Failed(format!("{err:#}"))),
            },
            Wanted::Terminal(start) => {
                let origin = Origin::of(&start);
                match self.terminals.open(id, start, self.font_size) {
                    Ok(view) => Pane::Terminal {
                        id,
                        view: Box::new(view),
                        control: Box::default(),
                        origin,
                    },
                    Err(err) => return Err(Answer::Failed(format!("{err:#}"))),
                }
            }
        };
        self.requested.push(id);
        self.workspace.strip_mut().open_after(index, opened);
        Ok(id)
    }

    /// Tells the user that a program in the terminal showing `session` asked for what they see.
    fn asker_notice(&self, session: u128) -> String {
        let directory = self
            .workspace
            .label(session)
            .and_then(|label| display_text::line(label));
        match directory {
            Some(directory) => format!("opened by the terminal in {directory}"),
            None => "opened by a terminal".to_owned(),
        }
    }

    /// Where the terminal showing `asker` is in the strip, or nothing when this window does not show it.
    fn index_of_asker(&self, asker: u128) -> Option<usize> {
        // That of the column under it, as the terminal over the columns has no place among them.
        let under = || self.workspace.strip().focused_index();
        self.index_of_session(asker)
            .or_else(|| self.drops_down(asker).then(under))
    }

    /// Where the terminal showing `session` is in the strip.
    fn index_of_session(&self, session: u128) -> Option<usize> {
        self.workspace
            .strip()
            .items()
            .position(|item| item.session() == Some(session))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, TryRecvError};
    use std::time::{Duration, Instant};

    use super::MOST_REQUESTED;
    use crate::app::fake_page::PageLog;
    use crate::app::pane::Pane;
    use crate::app::strip_app::Flow;
    use crate::app::strip_app::rig::{
        ALT, App, CMD, CMD_SHIFT, Log, MINUTE, Shared, app_with_clipboard, app_with_pages,
        app_with_two_terminals, ask, ask_until, end_session, focused_hints_open, home, last_start,
        lost, open_hints, open_page, pane_ids, press, press_enter, request, run_make,
    };
    use crate::domain::pane_id::PaneId;
    use crate::domain::strip_keys::Modifiers;
    use crate::domain::working_dir::CwdChange;
    use crate::port::column_request::{Answer, ColumnRequest, Wanted};
    use crate::port::event::AppEvent;
    use crate::port::terminals::{SessionEnd, Start, Terminal};

    #[test]
    fn a_page_the_focused_page_asks_for_opens_after_it_and_takes_the_focus() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_page(&mut app);
        press(&mut app, ALT, "h");
        let before = pane_ids(&app);
        let (opener, _) = pages.borrow().opened[0].clone();
        assert_eq!(
            app.handle(AppEvent::PageRequested { opener }),
            Flow::Continue
        );
        let [(new, asked)] = pages.borrow().opened_for[..] else {
            panic!("expected one page to open");
        };
        assert_eq!(asked, opener);
        assert_eq!(pane_ids(&app), vec![before[0], before[1], new, before[2]]);
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(new));
    }

    #[test]
    fn a_page_asked_for_out_of_focus_opens_after_the_one_that_asked_and_leaves_the_focus() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        press(&mut app, ALT, "c");
        let before = pane_ids(&app);
        let (opener, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageRequested { opener });
        let (new, _) = pages.borrow().opened_for[0];
        assert_eq!(pane_ids(&app), vec![before[0], opener, new, before[2]]);
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(before[2]));
    }

    /// Has the page opened first ask for another, naming the one that asked.
    fn request_page(app: &mut App, pages: &Shared<PageLog>) -> PaneId {
        let (opener, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageRequested { opener });
        assert_eq!(pages.borrow().opened_for.len(), 1);
        opener
    }

    #[test]
    fn a_page_that_asks_for_another_leaves_the_prompt_over_it_to_the_user() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        press(&mut app, Modifiers::default(), "o");
        *app.prompt_mut().unwrap() = "exam".to_owned();
        let opener = request_page(&mut app, &pages);
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(opener));
        assert_eq!(app.prompt_mut().map(|text| text.as_str()), Some("exam"));
    }

    #[test]
    fn a_page_that_asks_for_another_leaves_its_hints_to_the_user() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_hints(&mut app, &pages);
        request_page(&mut app, &pages);
        assert!(focused_hints_open(&app));
    }

    #[test]
    fn a_page_under_the_finder_or_the_terminal_over_the_columns_does_not_move_the_focus() {
        for key in ["g", "t"] {
            let (mut app, _log, pages) = app_with_pages(&[]);
            open_page(&mut app);
            press(&mut app, ALT, key);
            let opener = request_page(&mut app, &pages);
            press(&mut app, ALT, key);
            let focused = app.strip().focused().and_then(Pane::id);
            assert_eq!(focused, Some(opener), "{key}");
        }
    }

    #[test]
    fn a_page_opened_for_another_can_ask_for_one_itself() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let (opener, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageRequested { opener });
        let (second, _) = pages.borrow().opened_for[0];
        app.handle(AppEvent::PageRequested { opener: second });
        let (third, asked) = pages.borrow().opened_for[1];
        assert_eq!(asked, second);
        assert_eq!(pane_ids(&app)[1..], [opener, second, third]);
    }

    #[test]
    fn a_page_asked_for_that_cannot_open_leaves_the_strip_as_it_was() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        pages.borrow_mut().refuse_next_open = true;
        let before = pane_ids(&app);
        let (opener, _) = pages.borrow().opened[0].clone();
        assert_eq!(
            app.handle(AppEvent::PageRequested { opener }),
            Flow::Continue
        );
        assert_eq!(pane_ids(&app), before);
        assert_eq!(app.strip().focused().and_then(Pane::id), Some(opener));
    }

    #[test]
    fn a_page_asked_for_by_a_column_already_closed_does_not_open() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        let (opener, _) = pages.borrow().opened[0].clone();
        press(&mut app, CMD, "w");
        app.handle(AppEvent::PageRequested { opener });
        assert_eq!(pages.borrow().opened_for, vec![]);
        assert_eq!(app.strip().len(), 2);
    }

    /// What is told over the page at `index`, or `None` when no page is there or nothing is told.
    fn asked_by(app: &App, index: usize) -> Option<String> {
        match app.strip().items().nth(index) {
            Some(Pane::Page { asked_by, .. }) => asked_by.clone(),
            _ => None,
        }
    }

    /// Has the program in the terminal `pane` ask for `text` to be on the clipboard.
    fn copy_in(app: &mut App, pane: PaneId, text: &str) {
        app.handle(AppEvent::ProgramCopied {
            pane,
            text: text.to_owned(),
        });
    }

    #[test]
    fn a_program_puts_text_on_the_clipboard_only_where_the_user_lets_it() {
        let (mut app, log, _pages, clipboard) = app_with_clipboard(&[]);
        let (pane, _) = log.borrow().opened[0];
        copy_in(&mut app, pane, "unasked");
        app.settings.programs_copy = true;
        copy_in(&mut app, pane, "");
        copy_in(&mut app, pane, "asked");
        assert_eq!(clipboard.borrow().copied, vec!["asked".to_owned()]);
    }

    #[test]
    fn a_program_puts_text_on_the_clipboard_only_while_its_terminal_is_not_closed() {
        let (mut app, log, _pages, clipboard) = app_with_clipboard(&[4]);
        app.settings.programs_copy = true;
        app.settings.bring_back_within = MINUTE;
        press(&mut app, ALT, "t");
        press(&mut app, ALT, "t");
        assert!(app.drop_down().is_none());
        let [column, put_away] = [0, 1].map(|at| log.borrow().opened[at].0);
        copy_in(&mut app, put_away, "put away");
        press(&mut app, CMD, "w");
        copy_in(&mut app, column, "closed");
        press(&mut app, CMD_SHIFT, "t");
        copy_in(&mut app, column, "back");
        assert_eq!(clipboard.borrow().copied, ["put away", "back"]);
    }

    #[test]
    fn a_page_a_program_asks_for_opens_after_its_terminal_without_the_focus() {
        for (asker, page) in [(4, 2), (5, 3)] {
            let (mut app, _log, pages) = app_with_two_terminals();
            assert_eq!(
                ask(&mut app, asker, Wanted::Page(home())),
                Some(Answer::Opened { session: None })
            );
            assert_eq!(pages.borrow().opened[0].1, home());
            assert!(asked_by(&app, page).is_some(), "{asker}");
            assert!(matches!(
                app.strip().focused(),
                Some(Pane::Terminal { view, .. }) if view.session() == Some(5)
            ));
        }
    }

    #[test]
    fn a_terminal_a_program_asks_for_opens_after_its_own_without_the_focus() {
        let (mut app, log, _pages) = app_with_two_terminals();
        let run = run_make();
        ask(&mut app, 4, Wanted::Terminal(run.clone()));
        assert_eq!(last_start(&log), Some(run));
        let opened = log.borrow().opened[2].0;
        assert_eq!(app.strip().items().nth(2).unwrap().id(), Some(opened));
        assert_eq!(app.strip().focused_index(), 3);
    }

    /// An app in which a program has asked for a terminal and waits until the time given, and where it hears the answer.
    fn app_with_a_program_waiting() -> (App, Shared<Log>, Instant, Receiver<Answer>) {
        let (mut app, log, _pages) = app_with_two_terminals();
        let until = Instant::now() + MINUTE;
        let answered = ask_until(&mut app, 5, Wanted::Terminal(run_make()), until);
        (app, log, until, answered)
    }

    #[test]
    fn a_program_is_answered_once_the_session_of_its_terminal_is_known() {
        let (mut app, log, until, answered) = app_with_a_program_waiting();
        let before = until - Duration::from_secs(1);
        app.answer_programs(before);
        assert_eq!(answered.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(app.programs_wait_until(), Some(until));
        log.borrow().sessions[2].set(Some(6));
        app.answer_programs(before);
        assert_eq!(answered.try_recv(), Ok(Answer::Opened { session: Some(6) }));
        assert_eq!(app.programs_wait_until(), None);
    }

    #[test]
    fn a_command_that_ends_at_once_was_started_all_the_same() {
        let (mut app, log, until, answered) = app_with_a_program_waiting();
        log.borrow().sessions[2].set(Some(6));
        let (pane, _) = log.borrow().opened[2];
        end_session(&mut app, pane, SessionEnd::Exited { failed: true });
        app.answer_programs(until);
        assert_eq!(answered.try_recv(), Ok(Answer::Opened { session: Some(6) }));
    }

    #[test]
    fn a_shell_that_exits_as_soon_as_it_started_was_started_all_the_same() {
        let (mut app, log, _pages) = app_with_two_terminals();
        let until = Instant::now() + MINUTE;
        let shell = Wanted::Terminal(Start::Create { cwd: None });
        let answered = ask_until(&mut app, 5, shell, until);
        log.borrow().sessions[2].set(Some(6));
        let (pane, _) = log.borrow().opened[2];
        end_session(&mut app, pane, SessionEnd::Exited { failed: false });
        app.answer_programs(until);
        assert_eq!(answered.try_recv(), Ok(Answer::Opened { session: Some(6) }));
    }

    #[test]
    fn a_terminal_the_user_closes_as_soon_as_it_started_was_started_all_the_same() {
        let (mut app, log, until, answered) = app_with_a_program_waiting();
        log.borrow().sessions[2].set(Some(6));
        press(&mut app, ALT, "l");
        press(&mut app, CMD, "w");
        app.answer_programs(until);
        assert_eq!(answered.try_recv(), Ok(Answer::Opened { session: Some(6) }));
    }

    #[test]
    fn a_program_is_told_why_its_terminal_did_not_start() {
        let (mut app, log, until, answered) = app_with_a_program_waiting();
        let (pane, _) = log.borrow().opened[2];
        end_session(&mut app, pane, lost(false));
        app.answer_programs(until);
        assert_eq!(answered.try_recv(), Ok(Answer::Failed("why".to_owned())));
    }

    #[test]
    fn a_program_is_not_told_of_what_the_user_starts_in_place_of_its_terminal() {
        let (mut app, log, until, answered) = app_with_a_program_waiting();
        let (pane, _) = log.borrow().opened[2];
        press(&mut app, ALT, "l");
        end_session(&mut app, pane, lost(false));
        press_enter(&mut app);
        log.borrow().sessions[3].set(Some(7));
        app.answer_programs(until);
        assert_eq!(answered.try_recv(), Ok(Answer::Failed("why".to_owned())));
    }

    #[test]
    fn a_program_is_told_when_the_user_closes_its_terminal_before_it_started() {
        let (mut app, _log, until, answered) = app_with_a_program_waiting();
        press(&mut app, ALT, "l");
        press(&mut app, CMD, "w");
        app.answer_programs(until);
        assert_eq!(answered.try_recv(), Ok(Answer::Closed));
    }

    #[test]
    fn a_program_is_not_kept_waiting_for_longer_than_it_wants_to() {
        let (mut app, _log, until, answered) = app_with_a_program_waiting();
        app.answer_programs(until);
        assert_eq!(answered.try_recv(), Ok(Answer::Starting));
        assert_eq!(app.programs_wait_until(), None);
        assert_eq!(app.strip().len(), 4);
    }

    #[test]
    fn quitting_lets_go_of_the_programs_that_wait() {
        let (app, _log, _until, answered) = app_with_a_program_waiting();
        drop(app.into_terminals());
        assert_eq!(answered.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn a_requested_page_names_the_terminal_that_asked_until_a_key_is_pressed_on_it() {
        let (mut app, _log, _pages) = app_with_two_terminals();
        app.handle(AppEvent::Cwd(CwdChange {
            session: 5,
            cwd: Some("file:///home/me/a%E2%80%AEb".to_owned()),
        }));
        ask(&mut app, 5, Wanted::Page(home()));
        let told = Some("opened by the terminal in ~/ab".to_owned());
        assert_eq!(asked_by(&app, 3), told);
        press(&mut app, ALT, "l");
        assert_eq!(asked_by(&app, 3), told);
        press(&mut app, Modifiers::default(), "j");
        assert_eq!(asked_by(&app, 3), None);
    }

    #[test]
    fn a_terminal_that_reported_no_directory_asks_as_a_terminal() {
        let (mut app, _log, _pages) = app_with_two_terminals();
        ask(&mut app, 5, Wanted::Page(home()));
        assert_eq!(asked_by(&app, 3).as_deref(), Some("opened by a terminal"));
    }

    #[test]
    fn a_program_in_no_terminal_of_the_window_opens_nothing() {
        let (mut app, _log, _pages) = app_with_two_terminals();
        let answer = ask(&mut app, 6, Wanted::Page(home()));
        assert_eq!(answer, Some(Answer::NotHere));
        assert_eq!(app.strip().len(), 3);
    }

    /// What becomes of the request of a program in the terminal showing `asker` that waits no longer, and what the program hears.
    fn late(app: &App, asker: u128) -> (Option<ColumnRequest>, Result<Answer, TryRecvError>) {
        let now = Instant::now();
        let (request, answered) = request(asker, Wanted::Page(home()), now);
        (app.unless_late(request, now), answered.try_recv())
    }

    #[test]
    fn a_program_that_waits_no_longer_is_told_so_and_asks_for_nothing() {
        let (mut app, log, _pages) = app_with_two_terminals();
        press(&mut app, ALT, "t");
        log.borrow().sessions[2].set(Some(6));
        for asker in [5, 6] {
            let (request, answer) = late(&app, asker);
            assert!(request.is_none(), "{asker}");
            assert!(matches!(answer, Ok(Answer::Failed(_))), "{asker}");
        }
    }

    #[test]
    fn a_program_in_no_terminal_of_the_window_is_not_told_that_it_came_too_late() {
        let (app, _log, _pages) = app_with_two_terminals();
        let (request, answer) = late(&app, 6);
        assert!(request.is_some());
        assert_eq!(answer, Err(TryRecvError::Empty));
    }

    #[test]
    fn a_program_that_still_waits_gets_no_answer_before_there_is_one() {
        let (app, _log, _pages) = app_with_two_terminals();
        let now = Instant::now();
        let (request, answered) = request(5, Wanted::Page(home()), now + MINUTE);
        let request = app.unless_late(request, now);
        assert!(request.is_some());
        assert_eq!(answered.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn a_program_is_told_why_its_column_cannot_be_opened() {
        let (mut app, log, pages) = app_with_two_terminals();
        pages.borrow_mut().refuse_next_open = true;
        log.borrow_mut().refuse_next_open = true;
        for (wanted, why) in [
            (Wanted::Page(home()), "no page"),
            (Wanted::Terminal(Start::Create { cwd: None }), "refused"),
        ] {
            let answer = ask(&mut app, 5, wanted);
            assert_eq!(answer, Some(Answer::Failed(why.to_owned())));
        }
        assert_eq!(app.strip().len(), 3);
    }

    #[test]
    fn programs_open_no_more_columns_than_they_may_until_one_closes() {
        let (mut app, _log, pages) = app_with_two_terminals();
        for _ in 0..MOST_REQUESTED {
            let answer = ask(&mut app, 4, Wanted::Page(home()));
            assert_eq!(answer, Some(Answer::Opened { session: None }));
        }
        for asker in [4, 5] {
            let answer = ask(&mut app, asker, Wanted::Page(home()));
            assert_eq!(answer, Some(Answer::TooMany));
        }
        let (pane, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageClosed { pane });
        let answer = ask(&mut app, 5, Wanted::Page(home()));
        assert_eq!(answer, Some(Answer::Opened { session: None }));
    }
}
