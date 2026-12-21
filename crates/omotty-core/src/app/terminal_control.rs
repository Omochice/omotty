//! The keys omotty itself answers to on a terminal, ahead of the PTY.

use crate::domain::copy_mode::{CopyMode, Motion, SelectionKind};
use crate::domain::pty_keys::{Key, KeyInput};
use crate::domain::strip_keys::{Chord, Modifiers};
use crate::port::clipboard::Clipboard;
use crate::port::terminals::Terminal;

/// Where a key press on a terminal went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    /// To the terminal, to be written into its PTY.
    Terminal,
    /// To copy mode, which it started.
    EnteredCopyMode,
    /// To copy mode, already under way.
    CopyMode,
}

/// What omotty keeps of one terminal apart from the terminal itself: copy mode, while it is on.
#[derive(Debug, Default)]
pub struct TerminalControl {
    copy_mode: Option<CopyMode>,
}

/// What a key asks of copy mode.
#[derive(Debug, Clone, Copy)]
enum Command {
    Go(Motion),
    Select(SelectionKind),
    Copy,
    Leave,
}

// Held with the platform modifier, because a press holding it never writes to the PTY, so starting copy mode takes no key from the programs in the terminal.
const ENTER: Chord<'static> = Chord {
    modifiers: Modifiers {
        control: false,
        alt: false,
        shift: true,
        platform: true,
        function: false,
    },
    key: "c",
};

impl TerminalControl {
    /// Starts copy mode on Shift+Cmd+C, runs the copy-mode command a key stands for while it is on, and hands every other key to `terminal`.
    ///
    /// `chord` is the press read without the modifiers' effect on the key, and `input` the press as the keyboard layout produced it.
    /// While copy mode is on, no key reaches `terminal`.
    ///
    /// # Errors
    /// Fails when the selection cannot be put on `clipboard`, which leaves copy mode on with the selection in it.
    pub fn key<C: Clipboard>(
        &mut self,
        terminal: &mut impl Terminal,
        chord: Option<Chord<'_>>,
        input: &KeyInput,
        clipboard: &mut C,
    ) -> Result<Pressed, C::Error> {
        let Some(copy_mode) = &mut self.copy_mode else {
            if chord == Some(ENTER) {
                self.copy_mode = Some(CopyMode::new(terminal.freeze()));
                return Ok(Pressed::EnteredCopyMode);
            }
            terminal.key(input);
            return Ok(Pressed::Terminal);
        };
        let leave = match command(input) {
            Some(Command::Go(motion)) => {
                copy_mode.go(motion);
                false
            }
            Some(Command::Select(kind)) => {
                copy_mode.toggle_selection(kind);
                false
            }
            Some(Command::Copy) => match copy_mode.selected_text() {
                Some(text) => {
                    clipboard.copy(&text)?;
                    true
                }
                None => false,
            },
            Some(Command::Leave) => true,
            None => false,
        };
        if leave {
            self.leave(terminal);
        }
        Ok(Pressed::CopyMode)
    }

    /// Leaves copy mode, letting `terminal` show its screen as it changes again; nothing happens when copy mode is off.
    pub fn leave(&mut self, terminal: &mut impl Terminal) {
        if self.copy_mode.take().is_some() {
            terminal.unfreeze();
        }
    }

    /// Copy mode while it is on, for the UI to draw its cursor and selection.
    pub fn copy_mode(&self) -> Option<&CopyMode> {
        self.copy_mode.as_ref()
    }
}

/// The command `input` stands for in copy mode, as Vim binds its keys.
///
/// Shift is let through, as it is what types `$` and `V`.
fn command(input: &KeyInput) -> Option<Command> {
    let modifiers = input.modifiers;
    let text = match &input.key {
        Key::Escape => return Some(Command::Leave),
        Key::Character(text) if !(modifiers.alt || modifiers.platform) => text.as_str(),
        _ => return None,
    };
    let command = match text {
        "d" => Command::Go(Motion::HalfScreenDown),
        "u" => Command::Go(Motion::HalfScreenUp),
        // Vim takes these two with Control, and a page takes them bare, so both are read; no other key is bound with Control.
        _ if modifiers.control => return None,
        "h" => Command::Go(Motion::Left),
        "j" => Command::Go(Motion::Down),
        "k" => Command::Go(Motion::Up),
        "l" => Command::Go(Motion::Right),
        "0" => Command::Go(Motion::RowStart),
        "$" => Command::Go(Motion::RowEnd),
        "w" => Command::Go(Motion::NextWord),
        "b" => Command::Go(Motion::PreviousWord),
        "e" => Command::Go(Motion::WordEnd),
        "v" => Command::Select(SelectionKind::Characters),
        "V" => Command::Select(SelectionKind::Rows),
        "y" => Command::Copy,
        "q" => Command::Leave,
        _ => return None,
    };
    Some(command)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::app::fake_clipboard::{ClipboardLog, FakeClipboard, Unreachable};
    use crate::domain::copy_mode::RowSpan;
    use crate::domain::pty_keys::Key;
    use crate::domain::screen_text::ScreenText;
    use crate::domain::screen_text::tests::{at, hard, screen};
    use crate::domain::strip_keys::Modifiers;

    #[derive(Default)]
    struct FakeTerminal {
        screen: ScreenText,
        keys: RefCell<Vec<KeyInput>>,
        frozen: bool,
    }

    impl Terminal for FakeTerminal {
        fn session(&self) -> Option<u128> {
            None
        }

        fn key(&self, input: &KeyInput) {
            self.keys.borrow_mut().push(input.clone());
        }

        fn freeze(&mut self) -> ScreenText {
            assert!(!self.frozen, "frozen twice");
            self.frozen = true;
            self.screen.clone()
        }

        fn unfreeze(&mut self) {
            assert!(self.frozen, "unfrozen while not frozen");
            self.frozen = false;
        }
    }

    const SHIFT_CMD: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: true,
        platform: true,
        function: false,
    };

    struct Rig {
        control: TerminalControl,
        terminal: FakeTerminal,
        clipboard: Rc<RefCell<ClipboardLog>>,
    }

    /// A terminal showing `text` on screen, with the cursor at its top-left cell.
    fn rig(text: ScreenText) -> Rig {
        Rig {
            control: TerminalControl::default(),
            terminal: FakeTerminal {
                screen: text,
                ..FakeTerminal::default()
            },
            clipboard: Rc::new(RefCell::new(ClipboardLog::default())),
        }
    }

    fn typed(text: &str, modifiers: Modifiers) -> KeyInput {
        KeyInput {
            key: Key::Character(text.to_owned()),
            text: Some(text.to_owned()),
            modifiers,
        }
    }

    impl Rig {
        fn press(
            &mut self,
            chord: Option<Chord<'_>>,
            input: &KeyInput,
        ) -> Result<Pressed, Unreachable> {
            let mut clipboard = FakeClipboard(Rc::clone(&self.clipboard));
            self.control
                .key(&mut self.terminal, chord, input, &mut clipboard)
        }

        /// Presses the keys typing each character of `keys` in turn, Shift held for a capital or a symbol.
        fn type_keys(&mut self, keys: &str) {
            for key in keys.chars() {
                let shift = !(key.is_ascii_lowercase() || key.is_ascii_digit());
                let modifiers = Modifiers {
                    shift,
                    ..Modifiers::default()
                };
                let text = key.to_string();
                let chord_key = key.to_ascii_lowercase().to_string();
                let pressed = self.press(
                    Some(Chord {
                        modifiers,
                        key: &chord_key,
                    }),
                    &typed(&text, modifiers),
                );
                assert_eq!(pressed, Ok(Pressed::CopyMode), "{key}");
            }
        }

        fn enter(&mut self) {
            let pressed = self.press(
                Some(Chord {
                    modifiers: SHIFT_CMD,
                    key: "c",
                }),
                &typed("C", SHIFT_CMD),
            );
            assert_eq!(pressed, Ok(Pressed::EnteredCopyMode));
        }

        fn cursor(&self) -> Option<RowSpan> {
            self.control.copy_mode().map(CopyMode::cursor)
        }

        fn copied(&self) -> Vec<String> {
            self.clipboard.borrow().copied.clone()
        }
    }

    fn cursor_at(row: usize, col: usize) -> Option<RowSpan> {
        Some(RowSpan {
            row,
            first: col,
            last: col,
        })
    }

    fn escape() -> KeyInput {
        KeyInput {
            key: Key::Escape,
            text: None,
            modifiers: Modifiers::default(),
        }
    }

    fn two_rows() -> ScreenText {
        ScreenText {
            cursor: at(1, 1),
            ..screen(8, &[hard("foo bar"), hard("baz qux")])
        }
    }

    #[test]
    fn a_key_goes_to_the_terminal_until_shift_cmd_c_starts_copy_mode_on_its_frozen_screen() {
        let mut rig = rig(two_rows());
        let a = typed("a", Modifiers::default());
        assert_eq!(rig.press(None, &a), Ok(Pressed::Terminal));
        assert_eq!(*rig.terminal.keys.borrow(), vec![a]);
        rig.enter();
        assert!(rig.terminal.frozen);
        assert_eq!(rig.cursor(), cursor_at(1, 1));
    }

    #[test]
    fn shift_cmd_c_reached_without_its_chord_goes_to_the_terminal() {
        let mut rig = rig(two_rows());
        let pressed = rig.press(None, &typed("C", SHIFT_CMD));
        assert_eq!(pressed, Ok(Pressed::Terminal));
        assert!(!rig.terminal.frozen);
    }

    #[test]
    fn the_vim_keys_move_the_cursor() {
        let cases = [
            ("h", 1, 0),
            ("l", 1, 2),
            ("k", 0, 1),
            ("j", 1, 1),
            ("0", 1, 0),
            ("$", 1, 6),
            ("w", 1, 4),
            ("b", 1, 0),
            ("e", 1, 2),
        ];
        for (key, row, col) in cases {
            let mut rig = rig(two_rows());
            rig.enter();
            rig.type_keys(key);
            assert_eq!(rig.cursor(), cursor_at(row, col), "{key}");
        }
    }

    #[test]
    fn d_and_u_move_the_cursor_half_the_screen_with_control_held_or_not() {
        let control = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        for modifiers in [Modifiers::default(), control] {
            let mut rig = rig(two_rows());
            rig.enter();
            let chord = |key| Some(Chord { modifiers, key });
            assert_eq!(
                rig.press(chord("u"), &typed("u", modifiers)),
                Ok(Pressed::CopyMode)
            );
            assert_eq!(rig.cursor(), cursor_at(0, 1));
            assert_eq!(
                rig.press(chord("d"), &typed("d", modifiers)),
                Ok(Pressed::CopyMode)
            );
            assert_eq!(rig.cursor(), cursor_at(1, 1));
        }
    }

    #[test]
    fn every_other_key_in_copy_mode_is_kept_from_the_terminal() {
        let mut rig = rig(two_rows());
        rig.enter();
        let control = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let keys = [
            typed("x", Modifiers::default()),
            typed("h", control),
            typed("C", SHIFT_CMD),
            KeyInput {
                key: Key::Enter,
                text: Some("\r".to_owned()),
                modifiers: Modifiers::default(),
            },
        ];
        for key in &keys {
            assert_eq!(rig.press(None, key), Ok(Pressed::CopyMode), "{key:?}");
        }
        assert!(rig.terminal.keys.borrow().is_empty());
        assert_eq!(rig.cursor(), cursor_at(1, 1));
    }

    #[test]
    fn y_copies_the_selection_leaves_copy_mode_and_unfreezes_the_terminal() {
        let mut rig = rig(two_rows());
        rig.enter();
        rig.type_keys("0vey");
        assert_eq!(rig.copied(), vec!["baz".to_owned()]);
        assert_eq!(rig.cursor(), None);
        assert!(!rig.terminal.frozen);
    }

    #[test]
    fn capital_v_selects_whole_rows_to_copy() {
        let mut rig = rig(two_rows());
        rig.enter();
        rig.type_keys("Vky");
        assert_eq!(rig.copied(), vec!["foo bar\nbaz qux".to_owned()]);
    }

    #[test]
    fn y_without_a_selection_copies_nothing_and_stays_in_copy_mode() {
        let mut rig = rig(two_rows());
        rig.enter();
        rig.type_keys("y");
        assert!(rig.copied().is_empty());
        assert!(rig.terminal.frozen);
        assert_eq!(rig.cursor(), cursor_at(1, 1));
    }

    #[test]
    fn escape_and_q_leave_copy_mode_without_copying() {
        for leave in [escape(), typed("q", Modifiers::default())] {
            let mut rig = rig(two_rows());
            rig.enter();
            rig.type_keys("v");
            assert_eq!(rig.press(None, &leave), Ok(Pressed::CopyMode));
            assert!(rig.copied().is_empty());
            assert_eq!(rig.cursor(), None);
            assert!(!rig.terminal.frozen);
            let a = typed("a", Modifiers::default());
            assert_eq!(rig.press(None, &a), Ok(Pressed::Terminal));
        }
    }

    #[test]
    fn a_selection_the_clipboard_refused_is_kept_frozen_in_copy_mode() {
        let mut rig = rig(two_rows());
        rig.enter();
        rig.type_keys("ve");
        rig.clipboard.borrow_mut().refuse_next = true;
        let y = typed("y", Modifiers::default());
        assert_eq!(rig.press(None, &y), Err(Unreachable));
        assert!(rig.terminal.frozen);
        assert_eq!(rig.cursor(), cursor_at(1, 2));
        rig.type_keys("y");
        assert_eq!(rig.copied(), vec!["az".to_owned()]);
        assert!(!rig.terminal.frozen);
    }

    #[test]
    fn leaving_unfreezes_the_terminal_once_and_does_nothing_out_of_copy_mode() {
        let mut rig = rig(two_rows());
        rig.control.leave(&mut rig.terminal);
        rig.enter();
        rig.control.leave(&mut rig.terminal);
        rig.control.leave(&mut rig.terminal);
        assert!(!rig.terminal.frozen);
        assert_eq!(rig.cursor(), None);
    }
}
