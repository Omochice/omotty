//! Copy mode as the user works it, by keys alone.

use crate::domain::copy_mode::{CopyMode, Miss};
use crate::domain::copy_mode_keys::{CopyCommand, CopyKeys};
use crate::domain::key_stroke::KeyStroke;
use crate::domain::screen_text::ScreenText;
use crate::domain::sequences::Typing;
use crate::domain::strip_keys::Chord;
use crate::domain::text_search::{Direction, Pattern};
use crate::port::clipboard::Clipboard;

/// A copy mode under way and the keys typed in it.
#[derive(Debug)]
pub struct Copying {
    mode: CopyMode,
    typing: Typing,
    prompt: Option<SearchPrompt>,
}

/// A line of text being typed to look for.
#[derive(Debug)]
struct SearchPrompt {
    direction: Direction,
    text: String,
}

/// Whether copy mode goes on after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    /// It does.
    Stay,
    /// The user is done with it.
    Leave,
}

impl Copying {
    /// Starts over `screen`, at the character under its cursor.
    pub fn over(screen: ScreenText) -> Self {
        Self {
            mode: CopyMode::new(screen),
            typing: Typing::default(),
            prompt: None,
        }
    }

    /// Does what a key press asks for by `keys`, if anything, where `chord` is the press read without the modifiers' effect on the key.
    ///
    /// A key pressed while text is typed to look for does nothing, as the UI edits the text from the same key events.
    /// One that starts a selection does not take it back by being held on.
    ///
    /// # Errors
    /// Fails when the selection cannot be put on `clipboard`, which leaves the selection as it was.
    pub fn key<C: Clipboard>(
        &mut self,
        keys: &CopyKeys,
        chord: Option<Chord<'_>>,
        stroke: &KeyStroke,
        clipboard: &mut C,
    ) -> Result<After, C::Error> {
        if self.prompt.is_some() {
            return Ok(After::Stay);
        }
        match keys.command(&mut self.typing, &stroke.input, chord) {
            Some(CopyCommand::Go(motion)) => self.mode.go(motion),
            Some(CopyCommand::Select(_)) if stroke.repeat => {}
            Some(CopyCommand::Select(kind)) => self.mode.toggle_selection(kind),
            Some(CopyCommand::Search(direction)) => self.ask(direction),
            Some(CopyCommand::NextMatch) => self.mode.next_match(),
            Some(CopyCommand::PreviousMatch) => self.mode.previous_match(),
            Some(CopyCommand::Copy) => return self.copy(clipboard),
            Some(CopyCommand::Leave) => return Ok(After::Leave),
            None => {}
        }
        Ok(After::Stay)
    }

    /// Copies the text selected, after which the user is done with copy mode, or does nothing where nothing but blanks is.
    ///
    /// While text is typed to look for, copying is about that text and so left to the UI.
    ///
    /// # Errors
    /// Fails when the text cannot be put on `clipboard`.
    pub fn copy<C: Clipboard>(&self, clipboard: &mut C) -> Result<After, C::Error> {
        if self.prompt.is_some() {
            return Ok(After::Stay);
        }
        // Vim yanks blanks and empty rows as well, but into a register of many, while copying them here would only throw away what the one clipboard holds.
        let text = self.mode.selected_text();
        let Some(text) = text.filter(|text| !text.trim().is_empty()) else {
            return Ok(After::Stay);
        };
        clipboard.copy(&text)?;
        Ok(After::Leave)
    }

    /// Asks for text to look for in `direction`.
    pub fn ask(&mut self, direction: Direction) {
        self.prompt = Some(SearchPrompt {
            direction,
            text: String::new(),
        });
    }

    /// Whether text is typed to look for.
    pub fn is_asking(&self) -> bool {
        self.prompt.is_some()
    }

    /// The text typed to look for and the way it is looked for, for the UI to edit in place, or `None` while none is asked for.
    pub fn prompt_mut(&mut self) -> Option<(Direction, &mut String)> {
        self.prompt
            .as_mut()
            .map(|prompt| (prompt.direction, &mut prompt.text))
    }

    /// Looks for the text typed and stops asking for more; without any text nothing is looked for.
    pub fn submit_prompt(&mut self) {
        let Some(SearchPrompt { direction, text }) = self.prompt.take() else {
            return;
        };
        if let Some(pattern) = Pattern::new(&text) {
            self.mode.search(pattern, direction);
        }
    }

    /// Stops asking for text to look for.
    pub fn dismiss_prompt(&mut self) {
        self.prompt = None;
    }

    /// What to tell the user of the last search, if it needs telling.
    pub fn notice(&self) -> Option<&'static str> {
        let miss = self.mode.miss().filter(|_| self.prompt.is_none())?;
        Some(match miss {
            Miss::Everywhere => "nothing found",
            // By direction rather than of the screen as a whole, which may well have a match on the other side of the cursor.
            Miss::OnScreen(Direction::Up) => "nothing found further up on the screen",
            Miss::OnScreen(Direction::Down) => "nothing found further down on the screen",
        })
    }

    /// The cursor and the selection over the text.
    pub fn mode(&self) -> &CopyMode {
        &self.mode
    }

    /// The cursor and the selection over the text, for giving them more of it.
    pub fn mode_mut(&mut self) -> &mut CopyMode {
        &mut self.mode
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::app::fake_clipboard::FakeClipboard;
    use crate::domain::key_input::{Key, KeyInput};
    use crate::domain::key_stroke::{Code, KeyCode};
    use crate::domain::screen_text::tests::{at, hard, screen};
    use crate::domain::strip_keys::Modifiers;

    /// Copy mode with the cursor on the second of three rows, the others of which hold `ab`.
    fn copying() -> Copying {
        Copying::over(ScreenText {
            cursor: at(1, 0),
            ..screen(4, &[hard("ab"), hard("x"), hard("ab")])
        })
    }

    fn press(copying: &mut Copying, key: Key) -> After {
        let stroke = KeyStroke {
            input: KeyInput {
                key,
                text: None,
                modifiers: Modifiers::default(),
            },
            code: KeyCode(1),
            position: Code::Unidentified,
            pressed: true,
            repeat: false,
        };
        let mut clipboard = FakeClipboard(Rc::default());
        copying
            .key(&CopyKeys::default(), None, &stroke, &mut clipboard)
            .unwrap()
    }

    fn type_key(copying: &mut Copying, text: &str) -> After {
        press(copying, Key::Character(text.to_owned()))
    }

    fn row(copying: &Copying) -> usize {
        copying.mode().cursor().row
    }

    #[test]
    fn slash_and_question_mark_ask_for_text_and_look_for_it_down_and_up() {
        for (key, direction, found) in [("/", Direction::Down, 2), ("?", Direction::Up, 0)] {
            let mut copying = copying();
            type_key(&mut copying, key);
            let (asked, text) = copying.prompt_mut().unwrap();
            assert_eq!((asked, text.as_str()), (direction, ""));
            text.push_str("ab");
            copying.submit_prompt();
            assert_eq!(copying.prompt_mut(), None);
            assert_eq!(row(&copying), found, "{key}");
        }
    }

    #[test]
    fn keys_leave_copy_mode_alone_while_text_is_typed() {
        let mut copying = copying();
        type_key(&mut copying, "/");
        assert_eq!(type_key(&mut copying, "j"), After::Stay);
        assert_eq!(press(&mut copying, Key::Escape), After::Stay);
        assert_eq!(row(&copying), 1);
        copying.dismiss_prompt();
        assert_eq!(copying.prompt_mut(), None);
        assert_eq!(press(&mut copying, Key::Escape), After::Leave);
    }

    #[test]
    fn nothing_is_copied_while_text_is_typed() {
        let log = Rc::default();
        let mut clipboard = FakeClipboard(Rc::clone(&log));
        let mut copying = copying();
        type_key(&mut copying, "v");
        type_key(&mut copying, "/");
        assert_eq!(copying.copy(&mut clipboard), Ok(After::Stay));
        assert!(log.borrow().copied.is_empty());
        copying.dismiss_prompt();
        assert_eq!(copying.copy(&mut clipboard), Ok(After::Leave));
        assert_eq!(log.borrow().copied, vec!["x".to_owned()]);
    }

    #[test]
    fn n_goes_on_the_way_the_search_went_and_capital_n_back() {
        let mut copying = copying();
        type_key(&mut copying, "?");
        copying.prompt_mut().unwrap().1.push_str("ab");
        copying.submit_prompt();
        copying
            .mode_mut()
            .widen(screen(4, &[hard("ab"), hard("x"), hard("ab")]), 0);
        type_key(&mut copying, "n");
        assert_eq!(row(&copying), 2);
        type_key(&mut copying, "N");
        assert_eq!(row(&copying), 0);
    }

    #[test]
    fn a_search_that_finds_nothing_is_told_until_the_next_one_is_typed() {
        let mut copying = copying();
        assert_eq!(copying.notice(), None);
        copying.ask(Direction::Down);
        copying.prompt_mut().unwrap().1.push_str("zz");
        copying.submit_prompt();
        assert!(copying.notice().is_some());
        copying.ask(Direction::Down);
        assert_eq!(copying.notice(), None);
    }

    #[test]
    fn nothing_is_said_of_the_history_before_it_was_searched() {
        for (direction, on_screen) in [
            (Direction::Up, "nothing found further up on the screen"),
            (Direction::Down, "nothing found further down on the screen"),
        ] {
            let mut copying = copying();
            copying.ask(direction);
            copying.prompt_mut().unwrap().1.push_str("zz");
            copying.submit_prompt();
            assert_eq!(copying.notice(), Some(on_screen));
            let history = screen(4, &[hard("old"), hard("ab"), hard("x"), hard("ab")]);
            copying.mode_mut().widen(history, 0);
            assert_eq!(copying.notice(), Some("nothing found"));
        }
    }

    #[test]
    fn without_text_the_search_before_stays() {
        let mut copying = copying();
        for text in ["ab", ""] {
            type_key(&mut copying, "/");
            copying.prompt_mut().unwrap().1.push_str(text);
            copying.submit_prompt();
        }
        assert_eq!(row(&copying), 2);
        assert_eq!(copying.mode().matches().len(), 2);
    }
}
