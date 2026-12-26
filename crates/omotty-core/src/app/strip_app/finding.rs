//! Finding a column by its name.

use super::StripApp;
use crate::app::column_finder::{Candidate, ColumnFinder};
use crate::app::dashboard::terminal_headline;
use crate::app::pane::Pane;
use crate::domain::display_text;
use crate::domain::key_input::Key;
use crate::domain::key_stroke::KeyStroke;
use crate::domain::strip_keys::{Chord, StripAction};
use crate::port::clipboard::Clipboard;
use crate::port::pages::{Page, Pages};
use crate::port::terminals::Terminals;

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// What finds a column by its name, while it is open over the window.
    ///
    /// It takes every key meanwhile.
    pub fn finder(&self) -> Option<&ColumnFinder> {
        self.finder.as_ref()
    }

    /// What finds a column by its name, for handing it what the user types.
    pub fn finder_mut(&mut self) -> Option<&mut ColumnFinder> {
        self.finder.as_mut()
    }

    /// Closes what finds a column and focuses the one selected in it, if any.
    pub fn submit_finder(&mut self) {
        let picked = self.finder.take().and_then(|finder| finder.picked());
        if let Some(picked) = picked {
            self.focus_pane(picked);
        }
    }

    /// Closes what finds a column, leaving the focus where it is.
    pub fn dismiss_finder(&mut self) {
        self.finder = None;
    }

    /// Opens a finder over the names the columns have now.
    pub(super) fn open_finder(&mut self) {
        // The two prompts would otherwise be open at once, with one of them deaf.
        self.dismiss_prompt();
        let panes = self.workspace.strip().items();
        let named = panes.filter_map(|pane| Some((pane.id()?, self.name(pane))));
        let candidates = named
            .zip(1..)
            .map(|((pane, name), number)| Candidate { pane, number, name })
            .collect();
        self.finder = Some(ColumnFinder::over(candidates));
    }

    /// What a column is found by: what the dashboard says of a terminal, and the title and the address of a page.
    fn name(&self, pane: &Pane<T::Terminal, P::Page>) -> String {
        match pane {
            Pane::Terminal { .. } => {
                let session = pane.session();
                let status = session.and_then(|session| self.workspace.status(session));
                let directory = session.and_then(|session| self.workspace.label(session));
                terminal_headline(status.as_ref(), directory.map(String::as_str))
            }
            Pane::Page { view, control, .. } => {
                let title = view.title().filter(|_| control.held_back().is_none());
                let title = title.and_then(|title| display_text::line(&title));
                let parts: Vec<String> = title
                    .into_iter()
                    .chain(control.address(view.as_ref()).map(String::from))
                    .collect();
                if parts.is_empty() {
                    "page".to_owned()
                } else {
                    parts.join(" · ")
                }
            }
            Pane::Dashboard => "dashboard".to_owned(),
        }
    }

    /// Does what a key press asks of the open finder.
    ///
    /// The UI edits the text from the same key events, and submits it on Enter so that all typed before counts.
    pub(super) fn press_in_finder(&mut self, chord: Option<Chord<'_>>, stroke: &KeyStroke) {
        // The column picked is focused with the next frame, and what is pressed until then must not undo that.
        if self.finder.as_ref().is_some_and(ColumnFinder::is_submitted) {
            return;
        }
        let action = chord.and_then(|chord| self.settings.keys.strip.action(chord));
        if stroke.input.key == Key::Escape || action == Some(StripAction::FindColumn) {
            self.dismiss_finder();
        } else if let (Some(finder), Some(chord)) = (&mut self.finder, chord) {
            finder.key(chord);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use crate::app::strip_app::rig::{
        ALT, App, CMD, app_with, app_with_pages, chord, open_page, page_states, press, press_enter,
        press_escape, report_cwd, report_status, stroke,
    };
    use crate::domain::key_input::{Key, KeyInput};
    use crate::domain::strip_keys::Modifiers;

    /// What the open finder lists.
    fn found(app: &App) -> Vec<String> {
        let matches = app.finder().expect("no finder is open").matches();
        matches.iter().map(|found| found.name.clone()).collect()
    }

    #[test]
    fn alt_g_lists_the_columns_by_directory_status_title_and_address() {
        let (mut app, log, pages) = app_with_pages(&[1, 2]);
        report_cwd(&mut app, &log, "file://box/home/me/src");
        report_status(&mut app, &log, "working");
        open_page(&mut app);
        let state = Rc::clone(&page_states(&pages)[0]);
        *state.title.borrow_mut() = Some("Servo".to_owned());
        press(&mut app, ALT, "g");
        assert_eq!(
            found(&app),
            [
                "working · ~/src",
                "terminal",
                "Servo · https://example.test/"
            ]
        );
    }

    #[test]
    fn the_column_found_is_focused_and_no_key_typed_on_the_way_reaches_a_terminal() {
        let (mut app, log) = app_with(&[1, 2]);
        report_cwd(&mut app, &log, "file://box/srv");
        press(&mut app, ALT, "g");
        press(&mut app, Modifiers::default(), "s");
        press(&mut app, CMD, "w");
        press_enter(&mut app);
        assert!(app.finder().is_some());
        app.finder_mut().unwrap().narrow("srv".to_owned());
        app.submit_finder();
        assert!(app.finder().is_none());
        assert_eq!(app.strip().focused_index(), 1);
        assert_eq!(app.strip().len(), 3);
        assert!(log.borrow().keys.is_empty());
        press(&mut app, ALT, "a");
        assert_eq!(app.strip().focused_index(), 2);
    }

    #[test]
    fn enter_picks_what_was_selected_when_it_was_pressed_whatever_follows_before_the_next_frame() {
        let down = |app: &mut App| {
            press(app, Modifiers::default(), "down");
        };
        let after: [&dyn Fn(&mut App); 2] = [&down, &press_escape];
        for after in after {
            let (mut app, _) = app_with(&[1, 2, 3]);
            press(&mut app, ALT, "g");
            press(&mut app, Modifiers::default(), "t");
            down(&mut app);
            press_enter(&mut app);
            after(&mut app);
            app.finder_mut().unwrap().narrow("t".to_owned());
            app.submit_finder();
            assert_eq!(app.strip().focused_index(), 2);
        }
    }

    #[test]
    fn escape_or_alt_g_closes_the_finder_and_leaves_the_focus() {
        let (mut app, log) = app_with(&[1, 2]);
        press(&mut app, ALT, "g");
        let escape = KeyInput {
            key: Key::Escape,
            text: None,
            modifiers: Modifiers::default(),
        };
        app.key(Some(chord(Modifiers::default(), "escape")), &stroke(escape))
            .unwrap();
        assert!(app.finder().is_none());
        press(&mut app, ALT, "g");
        press(&mut app, ALT, "g");
        assert!(app.finder().is_none());
        assert_eq!(app.strip().focused_index(), 2);
        assert!(log.borrow().keys.is_empty());
    }

    #[test]
    fn the_finder_takes_the_place_of_the_prompt_of_a_page() {
        let (mut app, _log, _pages) = app_with_pages(&[]);
        open_page(&mut app);
        press(&mut app, Modifiers::default(), "/");
        press(&mut app, ALT, "g");
        assert!(app.finder().is_some());
        assert_eq!(app.prompt_mut(), None);
    }
}
