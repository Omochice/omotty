//! The terminal over the columns.

use super::{PaneOf, StripApp};
use crate::app::drop_down::Slot;
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::terminals::{Start, Terminals};

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// The terminal over the columns while it is in sight.
    pub fn drop_down(&self) -> Option<&PaneOf<T, P>> {
        self.workspace.drop_down().shown()
    }

    /// The terminal over the columns while it is in sight, for painting.
    pub fn drop_down_mut(&mut self) -> Option<&mut PaneOf<T, P>> {
        self.workspace.drop_down_mut().shown_mut()
    }

    /// Whether a terminal over the columns, in sight or not, shows `session`.
    pub(super) fn drops_down(&self, session: u128) -> bool {
        let shows = |pane: &PaneOf<T, P>| pane.session() == Some(session);
        self.workspace.drop_down().slot_where(shows).is_some()
    }

    /// Puts away the terminal over the columns, or brings up the editor left open or else the user's shell, which is started the first time.
    pub(super) fn toggle_drop_down(&mut self) -> Result<(), T::Error> {
        let drop_down = self.workspace.drop_down_mut();
        if drop_down.put_away()
            || drop_down.bring_up(Slot::Editor)
            || drop_down.bring_up(Slot::Shell)
        {
            return Ok(());
        }
        let cwd = self.new_shell_directory();
        let opened = self.terminal(Start::Create { cwd })?;
        self.workspace.drop_down_mut().open(Slot::Shell, opened);
        Ok(())
    }

    /// Ends the terminal over the columns in `slot`.
    pub(super) fn close_drop_down(&mut self, slot: Slot) {
        if let Some(closed) = self.workspace.drop_down_mut().close(slot) {
            self.release(closed);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::pane::Pane;
    use crate::app::strip_app::rig::{
        ALT, ALT_SHIFT, CMD, Refused, app_with, app_with_drop_down, app_with_pages, ask, chord,
        create_in, end_session, font_sizes, home, last_start, open_page, press, report_cwd, stroke,
        typed,
    };
    use crate::app::strip_app::{Flow, KeyFailed};
    use crate::domain::key_input::{Key, KeyInput};
    use crate::domain::strip_keys::Modifiers;
    use crate::port::column_request::{Answer, Wanted};
    use crate::port::terminals::{Lost, SessionEnd, Start};

    #[test]
    fn a_terminal_comes_up_over_the_columns_and_is_put_away_with_its_session_running() {
        let (mut app, log) = app_with_drop_down();
        assert_eq!(app.drop_down().and_then(Pane::session), Some(7));
        assert_eq!(app.strip().len(), 2);
        press(&mut app, ALT, "t");
        assert!(app.drop_down().is_none());
        press(&mut app, ALT, "t");
        assert_eq!(app.drop_down().and_then(Pane::session), Some(7));
        assert_eq!(log.borrow().opened.len(), 2);
        assert!(log.borrow().destroyed.is_empty());
    }

    #[test]
    fn the_terminal_over_the_columns_starts_where_the_focused_one_is() {
        let (mut app, log) = app_with(&[4]);
        log.borrow().sessions[0].set(Some(4));
        report_cwd(&mut app, &log, "file:///srv/a");
        press(&mut app, ALT, "t");
        assert_eq!(last_start(&log), Some(create_in("/srv/a")));
    }

    #[test]
    fn a_terminal_that_cannot_be_opened_over_the_columns_is_an_error() {
        let (mut app, log) = app_with(&[4]);
        log.borrow_mut().refuse_next_open = true;
        let outcome = app.key(Some(chord(ALT, "t")), &stroke(typed("t")));
        assert_eq!(outcome, Err(KeyFailed::Terminal(Refused)));
        assert!(app.drop_down().is_none());
    }

    #[test]
    fn closing_the_terminal_over_the_columns_ends_its_session_and_leaves_the_columns() {
        let (mut app, log) = app_with_drop_down();
        press(&mut app, CMD, "w");
        assert_eq!(log.borrow().destroyed, vec![7]);
        assert_eq!(app.strip().len(), 2);
        press(&mut app, ALT, "t");
        assert_eq!(log.borrow().opened.len(), 3);
    }

    #[test]
    fn the_terminal_over_the_columns_goes_when_its_shell_exits() {
        let (mut app, log) = app_with_drop_down();
        let (pane, _) = log.borrow().opened[1].clone();
        assert_eq!(
            end_session(&mut app, pane, SessionEnd::Exited { failed: false }),
            Flow::Continue
        );
        assert!(app.drop_down().is_none());
        assert_eq!(app.strip().len(), 2);
        assert_eq!(log.borrow().destroyed, vec![7]);
    }

    #[test]
    fn the_terminal_over_the_columns_that_lost_its_session_gets_another_with_enter() {
        let (mut app, log) = app_with_drop_down();
        let (pane, _) = log.borrow().opened[1].clone();
        let lost = Lost {
            reason: "gone".to_owned(),
            may_go_on: true,
        };
        end_session(&mut app, pane, SessionEnd::Lost(lost));
        let enter = KeyInput {
            key: Key::Enter,
            ..typed("\r")
        };
        app.key(None, &stroke(enter)).unwrap();
        assert_eq!(log.borrow().opened[2], (pane, Start::Attach(7)));
        assert_eq!(app.strip().len(), 2);
    }

    #[test]
    fn asking_for_something_among_the_columns_puts_the_terminal_over_them_away() {
        for key in ["h", "f", "c", "b", "0", "1"] {
            let (mut app, _log) = app_with_drop_down();
            press(&mut app, ALT, key);
            assert!(app.drop_down().is_none(), "{key}");
        }
        let (mut app, _log) = app_with_drop_down();
        app.open_page(home()).unwrap();
        assert!(app.drop_down().is_none());
    }

    #[test]
    fn a_chord_that_finds_nothing_to_do_among_the_columns_leaves_the_terminal_over_them_in_sight() {
        let cmd_shift = Modifiers { shift: true, ..CMD };
        for (modifiers, key) in [
            (ALT, "9"),
            (ALT, "l"),
            (ALT_SHIFT, "l"),
            (ALT, "a"),
            (cmd_shift, "t"),
        ] {
            let (mut app, _log) = app_with_drop_down();
            press(&mut app, modifiers, key);
            assert!(app.drop_down().is_some(), "{key}");
        }
    }

    #[test]
    fn a_column_that_cannot_be_opened_leaves_the_terminal_over_the_columns_in_sight() {
        let (mut app, log) = app_with_drop_down();
        log.borrow_mut().refuse_next_open = true;
        let outcome = app.key(Some(chord(ALT, "c")), &stroke(typed("c")));
        assert_eq!(outcome, Err(KeyFailed::Terminal(Refused)));
        assert!(app.drop_down().is_some());
    }

    #[test]
    fn the_terminal_over_the_columns_takes_the_font_size_and_stays() {
        let (mut app, log) = app_with_drop_down();
        press(&mut app, CMD, "=");
        assert_eq!(font_sizes(&log), vec![15.0, 15.0]);
        assert!(app.drop_down().is_some());
    }

    #[test]
    fn a_prompt_over_a_column_closes_when_the_terminal_over_it_comes_up() {
        let (mut app, _log, _pages) = app_with_pages(&[]);
        open_page(&mut app);
        press(&mut app, Modifiers::default(), "o");
        press(&mut app, ALT, "t");
        assert_eq!(app.prompt_mut(), None);
        press(&mut app, ALT, "t");
        assert_eq!(app.prompt_mut(), None);
    }

    #[test]
    fn a_search_is_typed_into_the_terminal_over_the_columns() {
        let (mut app, _log) = app_with_drop_down();
        press(&mut app, CMD, "f");
        app.prompt_mut().unwrap().push_str("foo");
        press(&mut app, ALT, "t");
        press(&mut app, ALT, "t");
        assert_eq!(app.prompt_mut(), None);
    }

    #[test]
    fn a_program_in_the_terminal_over_the_columns_opens_columns_after_the_one_under_it() {
        let (mut app, _log) = app_with_drop_down();
        assert_eq!(
            ask(&mut app, 7, Wanted::Page(home())),
            Some(Answer::Opened { session: None })
        );
        assert!(matches!(
            app.strip().items().nth(2),
            Some(Pane::Page { .. })
        ));
    }
}
