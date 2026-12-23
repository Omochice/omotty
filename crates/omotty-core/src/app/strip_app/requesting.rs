//! What pages and the programs in terminals ask of the window by themselves.

use std::fmt;

use super::StripApp;
use crate::app::page_control::PageControl;
use crate::app::pane::{Origin, Pane};
use crate::domain::display_text;
use crate::domain::pane_id::PaneId;
use crate::port::clipboard::Clipboard;
use crate::port::column_request::{Answer, Wanted};
use crate::port::pages::Pages;
use crate::port::terminals::Terminals;

/// How many of the columns programs asked for may be open at a time.
// Counted over all of them rather than per terminal, because a program can ask for terminals and have each of those ask in turn.
const MOST_REQUESTED: usize = 16;

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Puts `text` on the clipboard for the program that asked, where programs may do so.
    pub(super) fn copy_for_program(&mut self, text: &str) {
        // Without text there is only what the clipboard holds to lose.
        if self.settings.programs_copy && !text.is_empty() {
            // A refusal is not told, as the user pressed no key for it and the program hears of nothing either way.
            let _ = self.clipboard.copy(text);
        }
    }

    /// Opens the page that the page named `opener` asks for in a column right of it, focused only when `opener` is.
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
        let opened = Pane::Page {
            id,
            view: Box::new(view),
            control: PageControl::default(),
            asked_by: None,
        };
        let strip = self.workspace.strip_mut();
        // A page asks whenever its scripts like, so one the user is not on must not take the keys away from where they are typing.
        if index == strip.focused_index() {
            strip.open(opened);
        } else {
            strip.open_right_of(index, opened);
        }
        self.follow_focus();
    }

    /// Opens what a program in the terminal showing `asker` wants in a column right of that terminal, leaving the focus where it is.
    pub(super) fn open_for_program(&mut self, asker: u128, wanted: Wanted) -> Answer
    where
        T::Error: fmt::Display,
        P::Error: fmt::Display,
    {
        // Beside the column under it, as the terminal over the columns has no place among them.
        let under = || self.workspace.strip().focused_index();
        let index = self
            .index_of_session(asker)
            .or_else(|| self.drops_down(asker).then(under));
        let Some(index) = index else {
            return Answer::NotHere;
        };
        let strip = self.workspace.strip();
        self.requested
            .retain(|pane| strip.items().any(|item| item.id() == Some(*pane)));
        if self.requested.len() >= MOST_REQUESTED {
            return Answer::TooMany;
        }
        let id = self.ids.allocate();
        let opened = match wanted {
            Wanted::Page(url) => match self.pages.open(id, url) {
                Ok(view) => Pane::Page {
                    id,
                    view: Box::new(view),
                    control: PageControl::default(),
                    asked_by: Some(self.asker_notice(asker)),
                },
                Err(err) => return Answer::Failed(format!("{err:#}")),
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
                    Err(err) => return Answer::Failed(format!("{err:#}")),
                }
            }
        };
        self.requested.push(id);
        self.workspace.strip_mut().open_right_of(index, opened);
        Answer::Opened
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
    use super::MOST_REQUESTED;
    use crate::app::pane::Pane;
    use crate::app::strip_app::Flow;
    use crate::app::strip_app::rig::{
        ALT, App, CMD, app_with_clipboard, app_with_pages, app_with_two_terminals, ask,
        focused_hints_open, home, last_start, open_hints, open_page, pane_ids, press, run_make,
    };
    use crate::domain::strip_keys::Modifiers;
    use crate::domain::working_dir::CwdChange;
    use crate::port::column_request::{Answer, Wanted};
    use crate::port::event::AppEvent;
    use crate::port::terminals::{Start, Terminal};

    #[test]
    fn a_page_the_focused_page_asks_for_opens_right_of_it_and_takes_the_focus() {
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
    fn a_page_asked_for_out_of_focus_opens_right_of_the_one_that_asked_and_leaves_the_focus() {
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

    #[test]
    fn a_page_that_opens_for_the_focused_page_clears_its_hints() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_hints(&mut app, &pages);
        let (opener, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageRequested { opener });
        press(&mut app, ALT, "h");
        assert!(!focused_hints_open(&app));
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

    #[test]
    fn a_program_puts_text_on_the_clipboard_only_where_the_user_lets_it() {
        let (mut app, _log, _pages, clipboard) = app_with_clipboard(&[]);
        let copy = |app: &mut App, text: &str| {
            app.handle(AppEvent::ProgramCopied {
                text: text.to_owned(),
            })
        };
        copy(&mut app, "unasked");
        app.settings.programs_copy = true;
        copy(&mut app, "");
        copy(&mut app, "asked");
        assert_eq!(clipboard.borrow().copied, vec!["asked".to_owned()]);
    }

    #[test]
    fn a_page_a_program_asks_for_opens_right_of_its_terminal_without_the_focus() {
        for (asker, page) in [(4, 2), (5, 3)] {
            let (mut app, _log, pages) = app_with_two_terminals();
            assert_eq!(
                ask(&mut app, asker, Wanted::Page(home())),
                Some(Answer::Opened)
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
    fn a_terminal_a_program_asks_for_opens_right_of_its_own_without_the_focus() {
        let (mut app, log, _pages) = app_with_two_terminals();
        let run = run_make();
        let answer = ask(&mut app, 4, Wanted::Terminal(run.clone()));
        assert_eq!(answer, Some(Answer::Opened));
        assert_eq!(last_start(&log), Some(run));
        let opened = log.borrow().opened[2].0;
        assert_eq!(app.strip().items().nth(2).unwrap().id(), Some(opened));
        assert_eq!(app.strip().focused_index(), 3);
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
            assert_eq!(answer, Some(Answer::Opened));
        }
        for asker in [4, 5] {
            let answer = ask(&mut app, asker, Wanted::Page(home()));
            assert_eq!(answer, Some(Answer::TooMany));
        }
        let (pane, _) = pages.borrow().opened[0].clone();
        app.handle(AppEvent::PageClosed { pane });
        let answer = ask(&mut app, 5, Wanted::Page(home()));
        assert_eq!(answer, Some(Answer::Opened));
    }
}
