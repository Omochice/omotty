//! Who the keys go to.

use super::StripApp;
use crate::app::column_finder::ColumnFinder;
use crate::app::page_control::Overlay;
use crate::app::pane::Pane;
use crate::app::terminal_control::{Reading, TerminalControl};
use crate::domain::key_input::Key;
use crate::domain::key_stroke::KeyStroke;
use crate::domain::pane_id::PaneId;
use crate::domain::strip_keys::{Chord, StripAction};
use crate::port::clipboard::Clipboard;
use crate::port::pages::Pages;
use crate::port::terminals::Terminals;

/// What a key goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Listener {
    /// The strip, which answers to a chord of its own.
    Strip,
    /// What finds a column by its name.
    Finder,
    /// A pane, or what is open over it.
    Pane {
        /// The name of the pane, of which the dashboard has none.
        pane: Option<PaneId>,
        over: Option<Over>,
    },
}

/// What takes the keys of the pane it is open over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Over {
    Prompt,
    Labels,
    CopyMode,
    /// The notice that the terminal lost its session, which Enter and Escape answer.
    Loss,
    /// The notice that the page is held back, which Enter answers.
    HeldBack,
}

impl<T: Terminals, P: Pages, C: Clipboard> StripApp<T, P, C> {
    /// Whether the press `stroke`, whose chord is `chord`, is to be typed into the prompt that is open, if one is.
    ///
    /// A chord of the strip is not, unless a column is looked for, and neither is what follows an Enter that the finder has yet to act on, the press that opens the prompt or a key held on from one that went elsewhere.
    /// To be asked before [`Self::key`] is handed the press.
    pub fn may_be_typed(&self, chord: Option<Chord<'_>>, stroke: &KeyStroke) -> bool {
        // An input method keeps the presses it makes use of to itself, such as the first ones of Backspace, which then edits on.
        let edits_on = !self.pressed.contains_key(&stroke.code)
            && !matches!(stroke.input.key, Key::Enter | Key::Escape);
        // An Escape after the Enter would take the focus from the text before what was typed ahead of both is in it.
        let submitted = self.finder.as_ref().is_some_and(ColumnFinder::is_submitted);
        self.takes_text()
            && !submitted
            && self.strip_action(chord).is_none()
            && (edits_on || !self.is_left_over(chord, stroke))
    }

    /// Whether what the user types goes into a prompt or the finder rather than to a pane.
    pub fn takes_text(&self) -> bool {
        matches!(
            self.listener(),
            Listener::Finder
                | Listener::Pane {
                    over: Some(Over::Prompt),
                    ..
                }
        )
    }

    /// What the keys go to now.
    pub(super) fn listener(&self) -> Listener {
        if self.finder.is_some() {
            return Listener::Finder;
        }
        let focused = self.workspace.focused();
        Listener::Pane {
            pane: focused.and_then(Pane::id),
            over: focused.and_then(over),
        }
    }

    /// Whether `stroke`, whose chord is `chord`, is only a key still held from a press that went to something else than the keys go to now, or that would be taken back.
    ///
    /// The user meant the key for what it went to, and may not have seen yet that this is gone.
    pub(super) fn is_left_over(&self, chord: Option<Chord<'_>>, stroke: &KeyStroke) -> bool {
        let takes_back = || {
            self.strip_action(chord)
                .is_some_and(StripAction::takes_itself_back)
        };
        let goes_on = || self.pressed.get(&stroke.code) == Some(&self.listener_to(chord));
        stroke.repeat && (takes_back() || !goes_on())
    }

    /// Notes what the press `stroke`, whose chord is `chord`, goes to, for as long as its key is held.
    pub(super) fn note_press(&mut self, chord: Option<Chord<'_>>, stroke: &KeyStroke) {
        let listener = self.listener_to(chord);
        self.pressed.insert(stroke.code, listener);
    }

    /// What a press of `chord` goes to now.
    fn listener_to(&self, chord: Option<Chord<'_>>) -> Listener {
        match self.strip_action(chord) {
            Some(_) => Listener::Strip,
            None => self.listener(),
        }
    }

    /// What `chord` asks of the strip, which is nothing while a column is looked for, as every key belongs to that.
    pub(super) fn strip_action(&self, chord: Option<Chord<'_>>) -> Option<StripAction> {
        if self.finder.is_some() {
            return None;
        }
        self.settings.keys.strip.action(chord?)
    }
}

fn over<V, W>(pane: &Pane<V, W>) -> Option<Over> {
    match pane {
        Pane::Terminal { control, .. } => over_terminal(control),
        Pane::Page { control, .. } => match control.overlay() {
            Overlay::Prompt { .. } => Some(Over::Prompt),
            Overlay::Hints { .. } => Some(Over::Labels),
            Overlay::None => control.notice().map(|_| Over::HeldBack),
        },
        Pane::Dashboard => None,
    }
}

fn over_terminal(control: &TerminalControl) -> Option<Over> {
    match control.reading() {
        Some(Reading::CopyMode(copying)) if copying.is_asking() => Some(Over::Prompt),
        Some(Reading::CopyMode(_)) => Some(Over::CopyMode),
        Some(Reading::Links(_)) => Some(Over::Labels),
        None => control.lost().map(|_| Over::Loss),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use crate::app::strip_app::rig::{
        ALT, App, CMD, Log, app_running_a_command, app_with, app_with_clipboard, app_with_pages,
        chord, end_session, enter_copy_mode, focus_dashboard, focused_hints_open, held, hold,
        hold_enter, hold_escape, in_copy_mode, lost, open_hints, open_page, press, press_enter,
        press_escape, stroke, typed,
    };
    use crate::domain::key_input::{Key, KeyInput};
    use crate::domain::key_stroke::{KeyCode, KeyStroke};
    use crate::domain::screen_text::tests::{hard, screen};
    use crate::domain::strip_keys::Modifiers;

    const PLAIN: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: false,
        platform: false,
        function: false,
    };

    fn opened(log: &RefCell<Log>) -> usize {
        log.borrow().opened.len()
    }

    #[test]
    fn a_key_held_on_in_a_terminal_goes_on_typing_though_shift_goes_down_meanwhile() {
        let (mut app, log) = app_with(&[]);
        let shift = KeyInput {
            key: Key::Shift,
            text: None,
            modifiers: PLAIN,
        };
        press(&mut app, PLAIN, "a");
        hold(&mut app, PLAIN, "a");
        let shift = KeyStroke {
            code: KeyCode(2),
            ..stroke(shift)
        };
        app.key(None, &shift).unwrap();
        hold(&mut app, PLAIN, "a");
        let typed_into = log
            .borrow()
            .keys
            .iter()
            .filter(|key| **key == typed("a"))
            .count();
        assert_eq!(typed_into, 3);
    }

    #[test]
    fn escape_held_on_after_it_closed_the_finder_leaves_the_terminal_under_it_alone() {
        let (mut app, log, pane) = app_running_a_command();
        end_session(&mut app, pane, lost(false));
        press(&mut app, ALT, "g");
        press_escape(&mut app);
        hold_escape(&mut app);
        assert_eq!(opened(&log), 2);
        press_escape(&mut app);
        assert_eq!(opened(&log), 3);
    }

    #[test]
    fn enter_held_on_after_it_picked_a_column_types_nothing_there() {
        let (mut app, log) = app_with(&[1, 2]);
        press(&mut app, ALT, "g");
        press_enter(&mut app);
        app.submit_finder();
        hold_enter(&mut app);
        assert!(log.borrow().keys.is_empty());
    }

    /// Whether `key`, pressed with `modifiers` or held on, may be typed into a prompt.
    fn typed_as(app: &App, modifiers: Modifiers, key: &str) -> [bool; 2] {
        let pressed = stroke(KeyInput {
            modifiers,
            ..typed(key)
        });
        let chord = Some(chord(modifiers, key));
        [&pressed, &held(&pressed)].map(|stroke| app.may_be_typed(chord, stroke))
    }

    #[test]
    fn the_chords_of_the_strip_are_not_typed_until_a_column_is_looked_for() {
        let (mut app, _log) = app_with(&[]);
        for key in ["h", "j", "k", "l"] {
            assert_eq!(typed_as(&app, ALT, key), [false; 2], "{key}");
        }
        press(&mut app, ALT, "g");
        assert!(typed_as(&app, ALT, "h")[0]);
    }

    #[test]
    fn nothing_is_typed_into_the_finder_between_enter_and_the_next_frame() {
        let (mut app, _log) = app_with(&[1, 2]);
        press(&mut app, ALT, "g");
        press(&mut app, CMD, "enter");
        assert!(typed_as(&app, PLAIN, "a")[0]);
        press_enter(&mut app);
        for key in ["a", "escape"] {
            assert_eq!(typed_as(&app, PLAIN, key), [false; 2], "{key}");
        }
        app.finder_mut().unwrap().narrow(String::new());
        assert!(typed_as(&app, PLAIN, "a")[0]);
    }

    #[test]
    fn the_press_that_opens_a_prompt_is_not_typed_into_it() {
        let (mut app, _log, _pages) = app_with_pages(&[]);
        assert_eq!(typed_as(&app, PLAIN, "a"), [false; 2]);
        open_page(&mut app);
        assert_eq!(typed_as(&app, PLAIN, "o"), [false; 2]);
        press(&mut app, PLAIN, "o");
        assert!(typed_as(&app, PLAIN, "a")[0]);
        assert!(typed_as(&app, ALT, "q")[0]);
        assert_eq!(typed_as(&app, ALT, "h"), [false; 2]);
    }

    #[test]
    fn the_key_that_opened_a_prompt_is_not_typed_into_it_while_it_is_held() {
        let (mut app, _log, _pages) = app_with_pages(&[]);
        press(&mut app, ALT, "g");
        assert_eq!(typed_as(&app, ALT, "g"), [true, false]);
        app.dismiss_finder();
        press(&mut app, ALT, "q");
        press(&mut app, PLAIN, "/");
        assert_eq!(typed_as(&app, PLAIN, "/"), [true, false]);
        press(&mut app, PLAIN, "/");
        assert_eq!(typed_as(&app, PLAIN, "/"), [true, true]);
        open_page(&mut app);
        press(&mut app, PLAIN, "o");
        assert!(app.prompt_mut().is_some());
        assert_eq!(typed_as(&app, PLAIN, "o"), [true, false]);
    }

    #[test]
    fn a_key_whose_press_an_input_method_kept_edits_a_prompt_but_does_not_answer_it() {
        let (mut app, _log) = app_with(&[]);
        press(&mut app, ALT, "g");
        for (key, name, edits) in [
            (Key::Backspace, "backspace", true),
            (Key::Enter, "enter", false),
            (Key::Escape, "escape", false),
        ] {
            let unseen = KeyStroke {
                code: KeyCode(2),
                ..stroke(KeyInput {
                    key,
                    text: None,
                    modifiers: PLAIN,
                })
            };
            let typed = app.may_be_typed(Some(chord(PLAIN, name)), &held(&unseen));
            assert_eq!(typed, edits, "{name}");
        }
    }

    #[test]
    fn enter_held_on_after_it_submitted_a_prompt_does_nothing_to_what_is_under_it() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        press(&mut app, PLAIN, "/");
        press_enter(&mut app);
        app.submit_prompt();
        hold_enter(&mut app);
        assert!(pages.borrow().keys.is_empty());
    }

    /// Focuses the column of the terminal opened last by its row on the dashboard.
    fn pick_the_last_row(app: &mut App) {
        focus_dashboard(app);
        app.list_columns_on_the_dashboard();
        press(app, PLAIN, "j");
        press_enter(app);
        assert_eq!(app.strip().focused_index(), 2);
    }

    #[test]
    fn enter_held_on_after_it_picked_a_lost_command_does_not_run_that_again() {
        let (mut app, log, pane) = app_running_a_command();
        end_session(&mut app, pane, lost(false));
        pick_the_last_row(&mut app);
        hold_enter(&mut app);
        assert_eq!(opened(&log), 2);
    }

    #[test]
    fn enter_held_on_after_it_got_a_terminal_a_session_types_nothing_into_it() {
        let (mut app, log) = app_with(&[]);
        let (pane, _) = log.borrow().opened[0];
        end_session(&mut app, pane, lost(true));
        press_enter(&mut app);
        hold_enter(&mut app);
        assert_eq!(opened(&log), 2);
        assert!(log.borrow().keys.is_empty());
    }

    #[test]
    fn enter_held_on_answers_no_loss_that_comes_after_its_press() {
        let (mut app, log) = app_with(&[]);
        let (pane, _) = log.borrow().opened[0];
        press_enter(&mut app);
        end_session(&mut app, pane, lost(false));
        hold_enter(&mut app);
        assert_eq!(opened(&log), 1);
        press_enter(&mut app);
        end_session(&mut app, pane, lost(false));
        hold_enter(&mut app);
        assert_eq!(opened(&log), 2);
    }

    #[test]
    fn the_chord_that_labels_the_links_leaves_the_labels_up_while_it_is_held() {
        let (mut app, log) = app_with(&[]);
        log.borrow_mut().screen = screen(20, &[hard("https://a.example/")]);
        press(&mut app, ALT, "o");
        let labelled = app.listener();
        hold(&mut app, ALT, "o");
        assert_eq!(app.listener(), labelled);
        press(&mut app, PLAIN, "z");
        assert_ne!(app.listener(), labelled);
    }

    #[test]
    fn the_key_that_labels_a_page_leaves_the_labels_up_while_it_is_held() {
        let (mut app, _log, pages) = app_with_pages(&[]);
        open_page(&mut app);
        open_hints(&mut app, &pages);
        hold(&mut app, PLAIN, "f");
        assert!(focused_hints_open(&app));
    }

    #[test]
    fn a_key_held_on_after_it_left_copy_mode_types_nothing_until_it_is_pressed_again() {
        for key in ["q", "y"] {
            let (mut app, log) = app_with(&[]);
            enter_copy_mode(&mut app, &log);
            press(&mut app, PLAIN, "v");
            press(&mut app, PLAIN, key);
            assert_eq!(in_copy_mode(&app), 0, "{key}");
            hold(&mut app, PLAIN, key);
            assert!(log.borrow().keys.is_empty(), "{key}");
            press(&mut app, PLAIN, key);
            hold(&mut app, PLAIN, key);
            assert_eq!(log.borrow().keys, vec![typed(key); 2]);
        }
    }

    #[test]
    fn a_key_held_on_after_it_left_copy_mode_leaves_the_next_copy_mode_alone() {
        let (mut app, log) = app_with(&[]);
        enter_copy_mode(&mut app, &log);
        let q = KeyStroke {
            code: KeyCode(2),
            ..stroke(typed("q"))
        };
        app.key(Some(chord(PLAIN, "q")), &q).unwrap();
        assert_eq!(in_copy_mode(&app), 0);
        enter_copy_mode(&mut app, &log);
        app.key(Some(chord(PLAIN, "q")), &held(&q)).unwrap();
        assert_eq!(in_copy_mode(&app), 1);
    }

    #[test]
    fn a_key_held_on_after_it_closed_the_labels_or_picked_a_link_types_nothing() {
        for (key, columns) in [("z", 2), ("a", 3)] {
            let (mut app, log, pages) = app_with_pages(&[]);
            log.borrow_mut().screen = screen(20, &[hard("https://a.example/")]);
            press(&mut app, ALT, "o");
            press(&mut app, PLAIN, key);
            hold(&mut app, PLAIN, key);
            assert_eq!(app.strip().len(), columns, "{key}");
            assert!(log.borrow().keys.is_empty(), "{key}");
            assert!(pages.borrow().keys.is_empty(), "{key}");
        }
    }

    #[test]
    fn a_chord_held_on_after_it_took_the_labels_away_and_asked_for_a_search_types_nothing() {
        let (mut app, log) = app_with(&[]);
        log.borrow_mut().screen = screen(20, &[hard("https://a.example/")]);
        press(&mut app, ALT, "o");
        press(&mut app, CMD, "f");
        app.prompt_mut().unwrap().push_str("foo");
        hold(&mut app, CMD, "f");
        assert_eq!(
            app.prompt_mut().map(|text| text.clone()),
            Some("foo".to_owned())
        );
        assert!(log.borrow().keys.is_empty());
    }

    #[test]
    fn a_strip_chord_held_on_walks_over_the_columns_and_types_nothing_once_alt_is_up() {
        let (mut app, log) = app_with(&[1, 2, 3]);
        focus_dashboard(&mut app);
        press(&mut app, ALT, "l");
        hold(&mut app, ALT, "l");
        assert_eq!(app.strip().focused_index(), 2);
        hold(&mut app, PLAIN, "l");
        assert!(log.borrow().keys.is_empty());
    }

    #[test]
    fn a_chord_that_takes_itself_back_does_nothing_more_while_it_is_held() {
        let (mut app, _log) = app_with(&[1, 2]);
        press(&mut app, ALT, "t");
        hold(&mut app, ALT, "t");
        assert!(app.drop_down().is_some());
        press(&mut app, ALT, "t");
        hold(&mut app, ALT, "t");
        assert!(app.drop_down().is_none());
        press(&mut app, ALT, "1");
        press(&mut app, ALT, "a");
        hold(&mut app, ALT, "a");
        assert_eq!(app.strip().focused_index(), 2);
        press(&mut app, ALT, "g");
        hold(&mut app, ALT, "g");
        assert!(app.finder().is_some());
        press(&mut app, ALT, "g");
        hold(&mut app, ALT, "g");
        assert!(app.finder().is_none());
    }

    #[test]
    fn v_held_on_keeps_the_selection_it_started_while_a_motion_goes_on() {
        let (mut app, log, _pages, clipboard) = app_with_clipboard(&[]);
        enter_copy_mode(&mut app, &log);
        press(&mut app, PLAIN, "v");
        hold(&mut app, PLAIN, "v");
        press(&mut app, PLAIN, "l");
        hold(&mut app, PLAIN, "l");
        press(&mut app, PLAIN, "y");
        assert_eq!(clipboard.borrow().copied, vec!["hel".to_owned()]);
    }

    #[test]
    fn a_key_whose_press_nobody_saw_goes_nowhere_while_it_is_held() {
        let (mut app, log) = app_with(&[]);
        let a = stroke(typed("a"));
        app.key(None, &held(&a)).unwrap();
        app.key(None, &a).unwrap();
        app.key_released(&KeyStroke {
            pressed: false,
            ..a.clone()
        });
        app.key(None, &held(&a)).unwrap();
        assert_eq!(log.borrow().keys, vec![typed("a")]);
    }
}
