//! The keys omotty itself answers to on a terminal, ahead of the PTY.

mod dropping;
mod pointing;
mod selecting;

pub use dropping::Dropped;
pub use pointing::{Spot, Wheel};
pub use selecting::SelectStep;

use crate::app::copying::{After, Copying};
use crate::app::link_hints::{LinkHints, LinkPick};
use crate::domain::copy_mode::CopyMode;
use crate::domain::copy_mode_keys::CopyKeys;
use crate::domain::key_input::{Key, reaches_program};
use crate::domain::key_stroke::KeyStroke;
use crate::domain::scroll::Scroll;
use crate::domain::strip_keys::Chord;
use crate::domain::terminal_keys::TerminalAction;
use crate::domain::text_search::Direction;
use crate::domain::wheel::WheelRemainder;
use crate::port::clipboard::Clipboard;
use crate::port::pages::Url;
use crate::port::terminals::{History, Lost, PasteTooLong, Terminal};
use selecting::Selecting;

/// Where a key press on a terminal went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pressed {
    /// To the terminal, to be written into its PTY.
    Terminal,
    /// To copy mode, which it started.
    EnteredCopyMode,
    /// To copy mode, already under way.
    CopyMode,
    /// To the labels over the links, which it brought up or narrowed down.
    Links,
    /// To the link it picked, which leads here.
    Follow(Url),
    /// To the terminal, with what the clipboard held.
    Pasted,
    /// To the terminal, to show what it showed before.
    Scrolled,
    /// To omotty, asking for a session in place of the one the terminal lost.
    Reopen,
    /// Nowhere, as the terminal has no session to hear of it.
    Nowhere,
}

/// Why a key press on a terminal did not do what it asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalKeyFailed<CE> {
    /// The clipboard could not be used.
    Clipboard(CE),
    /// The text on the clipboard is more than the terminal takes.
    PasteTooLong,
}

/// What the user reads a terminal with, while its screen is held still.
#[derive(Debug)]
pub enum Reading {
    /// A cursor that selects text to copy.
    CopyMode(Copying),
    /// Labels over the links.
    Links(LinkHints),
}

/// What omotty keeps of one terminal apart from the terminal itself: what the user reads it with, how it lost its session, how far the wheel is on its way to the next line, and what the pointer is about to select.
#[derive(Debug, Default)]
pub struct TerminalControl {
    reading: Option<Reading>,
    lost: Option<Lost>,
    wheel: WheelRemainder,
    selecting: Selecting,
}

impl TerminalControl {
    /// Does what a key press asks for: `action` when its chord is bound to one, the command it stands for by `copy_keys` while copy mode is on, and otherwise whatever `terminal` makes of it.
    ///
    /// `chord` is the press read without the modifiers' effect on the key.
    /// While copy mode is on, or once the session is lost, no key reaches `terminal`.
    /// Copy mode answers to no action but [`TerminalAction::Copy`], while a key bound to any but the labels takes those away and acts, unless it types a letter.
    ///
    /// # Errors
    /// Fails when the selection cannot be put on `clipboard`, which leaves copy mode on with the selection in it, or when what `clipboard` holds cannot be pasted.
    pub fn key<C: Clipboard>(
        &mut self,
        terminal: &mut impl Terminal,
        action: Option<TerminalAction>,
        copy_keys: &CopyKeys,
        chord: Option<Chord<'_>>,
        stroke: &KeyStroke,
        clipboard: &mut C,
    ) -> Result<Pressed, TerminalKeyFailed<C::Error>> {
        match &mut self.reading {
            Some(Reading::CopyMode(copying)) => {
                let after = if action == Some(TerminalAction::Copy) {
                    copying.copy(clipboard)
                } else {
                    copying.key(copy_keys, chord, stroke, clipboard)
                }
                .map_err(TerminalKeyFailed::Clipboard)?;
                if after == After::Leave {
                    self.leave();
                }
                Ok(Pressed::CopyMode)
            }
            Some(Reading::Links(hints)) => match hints.press(&stroke.input) {
                LinkPick::Narrowed => Ok(Pressed::Links),
                LinkPick::Chosen(url) => {
                    self.leave();
                    Ok(Pressed::Follow(url))
                }
                LinkPick::Missed => {
                    self.leave();
                    Ok(Pressed::Links)
                }
                LinkPick::Closed => {
                    self.leave();
                    // The labels only go when asked for once more, as they would come up again looking the same.
                    let asked = action.filter(|asked| *asked != TerminalAction::Links);
                    if asked.is_some() {
                        self.act(terminal, asked, stroke, clipboard)
                    } else {
                        Ok(Pressed::Links)
                    }
                }
            },
            None => self.act(terminal, action, stroke, clipboard),
        }
    }

    /// Does what a key press asks for while the terminal is not being read.
    fn act<C: Clipboard>(
        &mut self,
        terminal: &mut impl Terminal,
        action: Option<TerminalAction>,
        stroke: &KeyStroke,
        clipboard: &mut C,
    ) -> Result<Pressed, TerminalKeyFailed<C::Error>> {
        Ok(match action {
            Some(TerminalAction::CopyMode) => {
                self.start_copy_mode(terminal);
                Pressed::EnteredCopyMode
            }
            Some(TerminalAction::Search) => {
                self.start_copy_mode(terminal);
                if let Some(copying) = self.copying_mut() {
                    // Nobody has put the cursor where it is: that is where the program has its own, or the corner of a terminal scrolled back.
                    copying.mode_mut().disregard_cursor();
                    copying.ask(Direction::Up);
                }
                Pressed::EnteredCopyMode
            }
            // Kept from the program all the same, which would hear of the chord only when nothing happens to be selected.
            Some(TerminalAction::Copy) => Pressed::Nowhere,
            Some(TerminalAction::Links) => {
                let screen = terminal.snapshot();
                self.reading =
                    LinkHints::over(&screen, terminal.marked_links()).map(Reading::Links);
                Pressed::Links
            }
            Some(TerminalAction::Scroll(scroll)) => {
                terminal.scroll(scroll);
                Pressed::Scrolled
            }
            _ if self.lost.is_some() => {
                if stroke.input.key == Key::Enter {
                    Pressed::Reopen
                } else {
                    Pressed::Nowhere
                }
            }
            Some(TerminalAction::Paste) => {
                if let Some(text) = clipboard.paste().map_err(TerminalKeyFailed::Clipboard)? {
                    terminal.scroll(Scroll::Bottom);
                    terminal
                        .paste(text)
                        .map_err(|PasteTooLong| TerminalKeyFailed::PasteTooLong)?;
                }
                Pressed::Pasted
            }
            Some(TerminalAction::JumpToPrompt(jump)) => {
                terminal.jump_to_prompt(jump);
                Pressed::Scrolled
            }
            None => {
                // What the program makes of the key shows at the bottom, and typing blindly into a terminal scrolled away from it is how commands get run by accident.
                if reaches_program(&stroke.input) {
                    terminal.scroll(Scroll::Bottom);
                }
                terminal.key(stroke);
                Pressed::Terminal
            }
        })
    }

    fn start_copy_mode(&mut self, terminal: &mut impl Terminal) {
        self.reading = Some(Reading::CopyMode(Copying::over(terminal.snapshot())));
        terminal.read_history();
    }

    /// Copy mode while it is on, for the text typed to look for in it.
    pub fn copying_mut(&mut self) -> Option<&mut Copying> {
        match &mut self.reading {
            Some(Reading::CopyMode(copying)) => Some(copying),
            _ => None,
        }
    }

    /// Lets go of what the user reads the terminal with, if anything.
    pub fn leave(&mut self) {
        self.reading = None;
        self.selecting = Selecting::default();
    }

    /// Has copy mode go on over the history `terminal` read for it.
    pub fn history_read(&mut self, terminal: &mut impl Terminal) {
        // Taken even when copy mode was left meanwhile, as the terminal would hold on to it otherwise.
        let history = terminal.take_history();
        if let (Some(Reading::CopyMode(copying)), Some(History { text, below })) =
            (&mut self.reading, history)
        {
            copying.mode_mut().widen(text, below);
        }
    }

    /// Has copy mode go on over what `terminal` kept of its session, unless it has everything the terminal showed already.
    pub fn history_kept(&mut self, terminal: &mut impl Terminal) {
        if self.copy_mode().is_some_and(|mode| !mode.is_whole()) {
            terminal.read_history();
        }
    }

    /// Notes that the terminal lost its session, whose last screen it goes on showing.
    pub fn lose(&mut self, lost: Lost) {
        self.lost = Some(lost);
    }

    /// How the terminal lost its session, if it did.
    pub fn lost(&self) -> Option<&Lost> {
        self.lost.as_ref()
    }

    /// What to tell the user over the terminal: what became of a search in it, or once nothing is read any more that it lost its session.
    // The loss waits although it is the graver of the two, because it would cover the last rows of the text being read, and the keys it names do something else meanwhile.
    pub fn notice(&self) -> Option<String> {
        match &self.reading {
            Some(Reading::CopyMode(copying)) => return copying.notice().map(str::to_owned),
            Some(Reading::Links(_)) => return None,
            None => {}
        }
        let Lost { reason, may_go_on } = self.lost.as_ref()?;
        Some(if *may_go_on {
            format!("disconnected: {reason} · Enter attaches again")
        } else {
            format!("the session is gone: {reason} · Enter starts a new shell")
        })
    }

    /// What the user reads the terminal with, for the UI to draw over the screen held still, or `None` while the terminal follows its program.
    pub fn reading(&self) -> Option<&Reading> {
        self.reading.as_ref()
    }

    /// Copy mode while it is on.
    pub fn copy_mode(&self) -> Option<&CopyMode> {
        match &self.reading {
            Some(Reading::CopyMode(copying)) => Some(copying.mode()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;
    use crate::app::fake_clipboard::{ClipboardLog, FakeClipboard, Unreachable};
    use crate::domain::font_size::FontSize;
    use crate::domain::key_input::KeyInput;
    use crate::domain::key_stroke::{Code, KeyCode};
    use crate::domain::links::Link;
    use crate::domain::mouse_report::MouseReport;
    use crate::domain::screen_text::tests::{at, hard, screen};
    use crate::domain::screen_text::{RowSpan, ScreenText};
    use crate::domain::scroll::PromptJump;
    use crate::domain::strip_keys::{ALT, CMD, Modifiers};
    use crate::port::terminals::{History, Modes, PagerKey};

    #[derive(Default)]
    struct FakeTerminal {
        screen: ScreenText,
        keys: RefCell<Vec<KeyInput>>,
        pasted: RefCell<Vec<String>>,
        scrolled: RefCell<Vec<Scroll>>,
        jumped: RefCell<Vec<PromptJump>>,
        marked: Vec<Link>,
        history: Option<History>,
        reads: Cell<usize>,
        full: bool,
    }

    impl Terminal for FakeTerminal {
        fn session(&self) -> Option<u128> {
            None
        }

        fn key(&self, stroke: &KeyStroke) {
            self.keys.borrow_mut().push(stroke.input.clone());
        }

        fn paste(&self, text: String) -> Result<(), PasteTooLong> {
            if self.full {
                return Err(PasteTooLong);
            }
            self.pasted.borrow_mut().push(text);
            Ok(())
        }

        fn scroll(&self, scroll: Scroll) {
            self.scrolled.borrow_mut().push(scroll);
        }

        fn modes(&self) -> Modes {
            Modes::default()
        }

        fn scrolled_back(&self) -> bool {
            false
        }

        fn press_pager_key(&self, _: PagerKey, _: u32) {}

        fn report_mouse(&self, _: MouseReport) {}

        fn scroll_lines(&self, _: i32) {}

        fn jump_to_prompt(&self, jump: PromptJump) {
            self.jumped.borrow_mut().push(jump);
        }

        fn snapshot(&mut self) -> ScreenText {
            self.screen.clone()
        }

        fn marked_links(&self) -> Vec<Link> {
            self.marked.clone()
        }

        fn read_history(&self) {
            self.reads.set(self.reads.get() + 1);
        }

        fn take_history(&mut self) -> Option<History> {
            self.history.take()
        }

        fn keep_screen(&mut self) {}

        fn keep_history(&mut self) {}

        fn take_up_history(&mut self) {}

        fn set_font_size(&mut self, _: FontSize) {}
    }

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

    const CONTROL: Modifiers = Modifiers {
        control: true,
        alt: false,
        shift: false,
        platform: false,
        function: false,
    };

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
            action: Option<TerminalAction>,
            input: &KeyInput,
        ) -> Result<Pressed, TerminalKeyFailed<Unreachable>> {
            let stroke = KeyStroke {
                input: input.clone(),
                code: KeyCode(1),
                position: Code::Unidentified,
                pressed: true,
                repeat: false,
            };
            let mut clipboard = FakeClipboard(Rc::clone(&self.clipboard));
            self.control.key(
                &mut self.terminal,
                action,
                &CopyKeys::default(),
                None,
                &stroke,
                &mut clipboard,
            )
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
                let pressed = self.press(None, &typed(&text, modifiers));
                assert_eq!(pressed, Ok(Pressed::CopyMode), "{key}");
            }
        }

        fn enter(&mut self) {
            let pressed = self.press(Some(TerminalAction::CopyMode), &typed("q", ALT));
            assert_eq!(pressed, Ok(Pressed::EnteredCopyMode));
        }

        fn label_links(&mut self) {
            let pressed = self.press(Some(TerminalAction::Links), &typed("o", ALT));
            assert_eq!(pressed, Ok(Pressed::Links));
            let labelled = matches!(self.control.reading(), Some(Reading::Links(_)));
            assert!(labelled);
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
    fn a_key_goes_to_the_terminal_until_copy_mode_starts_on_its_screen() {
        let mut rig = rig(two_rows());
        let a = typed("a", Modifiers::default());
        assert_eq!(rig.press(None, &a), Ok(Pressed::Terminal));
        assert_eq!(*rig.terminal.keys.borrow(), vec![a]);
        rig.enter();
        assert_eq!(rig.cursor(), cursor_at(1, 1));
    }

    #[test]
    fn a_key_whose_chord_asks_for_nothing_goes_to_the_terminal() {
        let mut rig = rig(two_rows());
        let pressed = rig.press(None, &typed("q", ALT));
        assert_eq!(pressed, Ok(Pressed::Terminal));
        assert_eq!(rig.cursor(), None);
    }

    /// The history "old", "foo bar" and so on, whose screen is [`two_rows`].
    fn history() -> History {
        let mut text = screen(12, &[hard("old")]);
        text.rows.extend(two_rows().rows);
        History { text, below: 0 }
    }

    #[test]
    fn copy_mode_goes_on_over_the_history_once_it_is_read() {
        let mut rig = rig(two_rows());
        rig.enter();
        assert_eq!(rig.terminal.reads.get(), 1);
        rig.terminal.history = Some(history());
        rig.control.history_read(&mut rig.terminal);
        rig.type_keys("kk0vey");
        assert_eq!(rig.copied(), vec!["old".to_owned()]);
    }

    #[test]
    fn a_search_starts_copy_mode_and_goes_up_into_the_history() {
        let mut rig = rig(two_rows());
        let pressed = rig.press(Some(TerminalAction::Search), &typed("f", CMD));
        assert_eq!(pressed, Ok(Pressed::EnteredCopyMode));
        assert_eq!(rig.terminal.reads.get(), 1);
        let copying = rig.control.copying_mut().unwrap();
        copying.prompt_mut().unwrap().1.push_str("old");
        copying.submit_prompt();
        assert!(rig.control.notice().is_some());
        rig.terminal.history = Some(history());
        rig.control.history_read(&mut rig.terminal);
        assert_eq!(rig.control.copy_mode().map(CopyMode::top), Some(0));
        assert_eq!(rig.control.notice(), None);
    }

    /// Looks for `text` with the search a chord starts, and returns where that gets: the first row shown of the history and the cursor on screen.
    fn sought(rig: &mut Rig, text: &str) -> (usize, Option<RowSpan>) {
        let _ = rig.press(Some(TerminalAction::Search), &typed("f", CMD));
        let copying = rig.control.copying_mut().unwrap();
        copying.prompt_mut().unwrap().1.push_str(text);
        copying.submit_prompt();
        rig.control.history_read(&mut rig.terminal);
        let top = rig.control.copy_mode().map(CopyMode::top);
        (top.unwrap(), rig.cursor())
    }

    #[test]
    fn a_search_looks_up_from_the_last_row_on_screen_wherever_the_cursor_of_the_program_is() {
        let rows = ["ab", "x", "ab", "y", "ab", "z", "ab"].map(hard);
        for (below, text, found) in [
            (0, "ab", (4, cursor_at(2, 0))),
            (1, "ab", (3, cursor_at(1, 0))),
            (2, "ab", (2, cursor_at(2, 0))),
            // Above the screen, and so found once the history is there.
            (1, "x", (0, cursor_at(1, 0))),
            // Below the screen alone, which is where the search gets last.
            (3, "z", (4, cursor_at(1, 0))),
        ] {
            let shown = 4 - below..7 - below;
            let mut rig = rig(screen(4, &rows[shown]));
            rig.terminal.history = Some(History {
                text: screen(4, &rows),
                below,
            });
            assert_eq!(sought(&mut rig, text), found, "{below} {text}");
        }
    }

    /// Asks once more for text to look for upwards, now from within copy mode.
    fn sought_again(rig: &mut Rig, text: &str) -> (usize, Option<RowSpan>) {
        rig.type_keys("?");
        let copying = rig.control.copying_mut().unwrap();
        copying.prompt_mut().unwrap().1.push_str(text);
        copying.submit_prompt();
        let top = rig.control.copy_mode().map(CopyMode::top);
        (top.unwrap(), rig.cursor())
    }

    /// A terminal scrolled back by a row, with a match in its corner, one on its last row and one above it.
    fn rig_scrolled_back() -> Rig {
        let rows = ["ab", "x", "ab", "y", "ab", "z"].map(hard);
        let mut rig = rig(screen(4, &rows[2..5]));
        rig.terminal.history = Some(History {
            text: screen(4, &rows),
            below: 1,
        });
        rig
    }

    #[test]
    fn a_search_after_one_that_found_nothing_or_was_given_up_looks_through_the_screen_too() {
        let last_on_screen = (2, cursor_at(2, 0));
        let mut rig = rig_scrolled_back();
        assert_eq!(sought(&mut rig, "typo"), (2, cursor_at(0, 0)));
        assert_eq!(sought_again(&mut rig, "ab"), last_on_screen);

        let mut rig = rig_scrolled_back();
        let _ = rig.press(Some(TerminalAction::Search), &typed("f", CMD));
        rig.control.copying_mut().unwrap().dismiss_prompt();
        rig.control.history_read(&mut rig.terminal);
        assert_eq!(sought_again(&mut rig, "ab"), last_on_screen);
    }

    #[test]
    fn a_search_goes_on_from_where_the_cursor_was_put_once_it_was() {
        let above_the_corner = (0, cursor_at(0, 0));
        let puts: [fn(&mut Rig); 3] = [
            |rig| rig.type_keys("0"),
            |rig| {
                let mode = rig.control.copying_mut().unwrap().mode_mut();
                mode.select_to(at(0, 0));
            },
            |rig| {
                sought_again(rig, "ab");
                sought_again(rig, "ab");
            },
        ];
        for put in puts {
            let mut rig = rig_scrolled_back();
            sought(&mut rig, "typo");
            put(&mut rig);
            assert_eq!(sought_again(&mut rig, "ab"), above_the_corner);
        }
    }

    #[test]
    fn cmd_c_copies_the_selection_and_leaves_copy_mode() {
        let mut rig = rig(two_rows());
        let copy = Some(TerminalAction::Copy);
        rig.enter();
        rig.type_keys("0ve");
        assert_eq!(rig.press(copy, &typed("c", CMD)), Ok(Pressed::CopyMode));
        assert_eq!(rig.copied(), vec!["baz".to_owned()]);
        assert_eq!(rig.cursor(), None);
    }

    #[test]
    fn cmd_c_with_nothing_selected_copies_nothing_and_stays_out_of_the_program() {
        let mut rig = rig(two_rows());
        let copy = Some(TerminalAction::Copy);
        assert_eq!(rig.press(copy, &typed("c", CMD)), Ok(Pressed::Nowhere));
        rig.enter();
        assert_eq!(rig.press(copy, &typed("c", CMD)), Ok(Pressed::CopyMode));
        assert_eq!(rig.cursor(), cursor_at(1, 1));
        assert!(rig.copied().is_empty());
        assert!(rig.terminal.keys.borrow().is_empty());
    }

    #[test]
    fn a_history_arriving_after_copy_mode_was_left_changes_nothing() {
        let mut rig = rig(two_rows());
        rig.terminal.history = Some(history());
        rig.control.history_read(&mut rig.terminal);
        assert!(rig.control.copy_mode().is_none());
        assert!(rig.terminal.history.is_none());
    }

    #[test]
    fn a_link_is_picked_by_its_label_and_its_keys_stay_out_of_the_terminal() {
        let mut rig = rig(screen(40, &[hard("http://a.example/ http://b.example/")]));
        rig.terminal.marked = vec![Link {
            url: Url::parse("https://c.example/").unwrap(),
            spans: vec![RowSpan {
                row: 0,
                first: 38,
                last: 39,
            }],
        }];
        let links = Some(TerminalAction::Links);
        assert_eq!(rig.press(links, &typed("o", ALT)), Ok(Pressed::Links));
        let Some(Reading::Links(hints)) = rig.control.reading() else {
            panic!("no links are labelled");
        };
        assert_eq!(hints.labels().count(), 3);
        let picked = rig.press(None, &typed("d", Modifiers::default()));
        let url = Url::parse("https://c.example/").unwrap();
        assert_eq!(picked, Ok(Pressed::Follow(url)));
        assert!(rig.control.reading().is_none());
        assert!(rig.terminal.keys.borrow().is_empty());
    }

    /// A terminal whose four links are labelled, of which `f` is the last.
    fn labelled() -> Rig {
        let row = "http://a.example/ http://b.example/";
        let mut rig = rig(screen(40, &[hard(row), hard(row)]));
        rig.label_links();
        rig
    }

    #[test]
    fn a_chord_on_a_letter_picks_no_link_but_does_what_it_is_bound_to() {
        let mut rig = labelled();
        let pressed = rig.press(Some(TerminalAction::Search), &typed("f", CMD));
        assert_eq!(pressed, Ok(Pressed::EnteredCopyMode));
        assert!(rig.control.copying_mut().unwrap().is_asking());
    }

    #[test]
    fn a_key_that_types_no_letter_does_what_it_is_bound_to_while_links_are_labelled() {
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        for modifiers in [shift, Modifiers::default()] {
            let mut rig = labelled();
            let page_up = KeyInput {
                key: Key::PageUp,
                text: None,
                modifiers,
            };
            let scroll = Some(TerminalAction::Scroll(Scroll::HalfPageUp));
            assert_eq!(rig.press(scroll, &page_up), Ok(Pressed::Scrolled));
            assert!(rig.control.reading().is_none());
        }
    }

    #[test]
    fn a_letter_of_no_label_only_takes_the_labels_away_whatever_it_is_bound_to() {
        let mut rig = labelled();
        let scroll = Some(TerminalAction::Scroll(Scroll::HalfPageUp));
        let pressed = rig.press(scroll, &typed("z", Modifiers::default()));
        assert_eq!(pressed, Ok(Pressed::Links));
        assert!(rig.control.reading().is_none());
    }

    #[test]
    fn a_chord_bound_to_nothing_or_to_the_labels_themselves_only_takes_them_away() {
        for (action, modifiers) in [(None, CONTROL), (Some(TerminalAction::Links), ALT)] {
            let mut rig = labelled();
            assert_eq!(
                rig.press(action, &typed("f", modifiers)),
                Ok(Pressed::Links)
            );
            assert!(rig.control.reading().is_none());
            assert!(rig.terminal.keys.borrow().is_empty());
        }
    }

    #[test]
    fn labels_go_away_with_a_key_of_none_and_do_not_come_up_without_links() {
        let mut rig = rig(screen(20, &[hard("http://a.example/")]));
        let links = Some(TerminalAction::Links);
        let _ = rig.press(links, &typed("o", ALT));
        assert_eq!(rig.press(None, &escape()), Ok(Pressed::Links));
        assert!(rig.control.reading().is_none());
        rig.terminal.screen = two_rows();
        assert_eq!(rig.press(links, &typed("o", ALT)), Ok(Pressed::Links));
        assert!(rig.control.reading().is_none());
    }

    #[test]
    fn paste_gives_the_terminal_what_the_clipboard_holds_instead_of_the_key() {
        let mut rig = rig(two_rows());
        rig.clipboard.borrow_mut().holds = Some("ls\n".to_owned());
        let pressed = rig.press(Some(TerminalAction::Paste), &typed("v", CMD));
        assert_eq!(pressed, Ok(Pressed::Pasted));
        assert_eq!(*rig.terminal.pasted.borrow(), vec!["ls\n".to_owned()]);
        assert!(rig.terminal.keys.borrow().is_empty());
    }

    #[test]
    fn pasting_from_a_clipboard_without_text_gives_the_terminal_nothing() {
        let mut rig = rig(two_rows());
        let pressed = rig.press(Some(TerminalAction::Paste), &typed("v", CMD));
        assert_eq!(pressed, Ok(Pressed::Pasted));
        assert!(rig.terminal.pasted.borrow().is_empty());
        assert!(rig.terminal.keys.borrow().is_empty());
    }

    #[test]
    fn a_bound_chord_scrolls_the_terminal_instead_of_reaching_the_program() {
        let mut rig = rig(two_rows());
        let up = Some(TerminalAction::Scroll(Scroll::HalfPageUp));
        assert_eq!(rig.press(up, &typed("u", ALT)), Ok(Pressed::Scrolled));
        assert_eq!(*rig.terminal.scrolled.borrow(), vec![Scroll::HalfPageUp]);
        assert!(rig.terminal.keys.borrow().is_empty());
    }

    #[test]
    fn a_bound_chord_jumps_to_another_prompt() {
        let mut rig = rig(two_rows());
        let previous = Some(TerminalAction::JumpToPrompt(PromptJump::Previous));
        assert_eq!(rig.press(previous, &typed("k", CMD)), Ok(Pressed::Scrolled));
        assert_eq!(*rig.terminal.jumped.borrow(), vec![PromptJump::Previous]);
    }

    #[test]
    fn typing_and_pasting_go_back_to_the_bottom() {
        let mut rig = rig(two_rows());
        let _ = rig.press(None, &typed("a", Modifiers::default()));
        assert_eq!(*rig.terminal.scrolled.borrow(), vec![Scroll::Bottom]);
        rig.clipboard.borrow_mut().holds = Some("ls".to_owned());
        let _ = rig.press(Some(TerminalAction::Paste), &typed("v", CMD));
        assert_eq!(*rig.terminal.scrolled.borrow(), vec![Scroll::Bottom; 2]);
    }

    #[test]
    fn a_modifier_pressed_alone_leaves_a_scrolled_terminal_where_it_is() {
        let mut rig = rig(two_rows());
        let shift = KeyInput {
            key: Key::Shift,
            text: None,
            modifiers: Modifiers::default(),
        };
        let _ = rig.press(None, &shift);
        assert!(rig.terminal.scrolled.borrow().is_empty());
    }

    #[test]
    fn a_paste_that_fails_says_why() {
        let mut rig = rig(two_rows());
        rig.clipboard.borrow_mut().refuse_next = true;
        assert_eq!(
            rig.press(Some(TerminalAction::Paste), &typed("v", CMD)),
            Err(TerminalKeyFailed::Clipboard(Unreachable))
        );
        rig.clipboard.borrow_mut().holds = Some("much".to_owned());
        rig.terminal.full = true;
        assert_eq!(
            rig.press(Some(TerminalAction::Paste), &typed("v", CMD)),
            Err(TerminalKeyFailed::PasteTooLong)
        );
    }

    #[test]
    fn nothing_is_pasted_in_copy_mode() {
        let mut rig = rig(two_rows());
        rig.clipboard.borrow_mut().holds = Some("ls".to_owned());
        rig.enter();
        let pressed = rig.press(Some(TerminalAction::Paste), &typed("v", CMD));
        assert_eq!(pressed, Ok(Pressed::CopyMode));
        assert!(rig.terminal.pasted.borrow().is_empty());
    }

    fn enter_key() -> KeyInput {
        KeyInput {
            key: Key::Enter,
            text: Some("\r".to_owned()),
            modifiers: Modifiers::default(),
        }
    }

    fn lost(may_go_on: bool) -> Lost {
        Lost {
            reason: "why".to_owned(),
            may_go_on,
        }
    }

    #[test]
    fn a_terminal_without_its_session_takes_no_keys_but_enter_which_asks_for_another() {
        let mut rig = rig(two_rows());
        rig.clipboard.borrow_mut().holds = Some("ls".to_owned());
        rig.control.lose(lost(true));
        let a = typed("a", Modifiers::default());
        assert_eq!(rig.press(None, &a), Ok(Pressed::Nowhere));
        assert_eq!(
            rig.press(Some(TerminalAction::Paste), &typed("v", CMD)),
            Ok(Pressed::Nowhere)
        );
        let prompt = Some(TerminalAction::JumpToPrompt(PromptJump::Previous));
        assert_eq!(rig.press(prompt, &typed("p", ALT)), Ok(Pressed::Nowhere));
        assert_eq!(rig.press(None, &enter_key()), Ok(Pressed::Reopen));
        assert!(rig.terminal.keys.borrow().is_empty());
        assert!(rig.terminal.pasted.borrow().is_empty());
    }

    #[test]
    fn a_terminal_without_its_session_still_scrolls() {
        let mut rig = rig(two_rows());
        rig.control.lose(lost(false));
        let up = Some(TerminalAction::Scroll(Scroll::StepUp));
        assert_eq!(rig.press(up, &typed("y", ALT)), Ok(Pressed::Scrolled));
        assert_eq!(*rig.terminal.scrolled.borrow(), [Scroll::StepUp]);
    }

    #[test]
    fn copy_mode_goes_on_over_the_history_kept_when_the_command_ended_under_it() {
        let mut rig = rig(two_rows());
        rig.enter();
        rig.control.history_kept(&mut rig.terminal);
        assert_eq!(rig.terminal.reads.get(), 2);
        rig.terminal.history = Some(History {
            text: two_rows(),
            below: 0,
        });
        rig.control.history_read(&mut rig.terminal);
        rig.control.history_kept(&mut rig.terminal);
        assert_eq!(rig.terminal.reads.get(), 2);
    }

    #[test]
    fn a_history_kept_is_not_read_for_a_copy_mode_that_is_off() {
        let mut rig = rig(two_rows());
        rig.control.history_kept(&mut rig.terminal);
        assert_eq!(rig.terminal.reads.get(), 0);
    }

    #[test]
    fn the_last_screen_of_a_lost_session_can_still_be_copied_from() {
        let mut rig = rig(two_rows());
        rig.control.lose(lost(false));
        rig.enter();
        rig.type_keys("0vey");
        assert_eq!(rig.copied(), vec!["baz".to_owned()]);
    }

    #[test]
    fn the_notice_says_what_enter_does() {
        let mut control = TerminalControl::default();
        assert_eq!(control.notice(), None);
        control.lose(lost(true));
        assert_eq!(
            control.notice().as_deref(),
            Some("disconnected: why · Enter attaches again")
        );
        control.lose(lost(false));
        assert_eq!(
            control.notice().as_deref(),
            Some("the session is gone: why · Enter starts a new shell")
        );
    }

    #[test]
    fn the_loss_of_the_session_is_not_told_over_what_is_being_read() {
        let mut rig = rig(screen(20, &[hard("http://a.example/")]));
        rig.control.lose(lost(false));
        let told = rig.control.notice();
        rig.enter();
        assert_eq!(rig.control.notice(), None);
        rig.control.copying_mut().unwrap().ask(Direction::Up);
        let copying = rig.control.copying_mut().unwrap();
        copying.prompt_mut().unwrap().1.push_str("absent");
        copying.submit_prompt();
        assert_eq!(
            rig.control.notice().as_deref(),
            Some("nothing found further up on the screen")
        );
        let _ = rig.press(None, &escape());
        assert_eq!(rig.control.notice(), told);
        let _ = rig.press(Some(TerminalAction::Links), &typed("o", ALT));
        assert!(rig.control.reading().is_some());
        assert_eq!(rig.control.notice(), None);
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
            assert_eq!(
                rig.press(None, &typed("u", modifiers)),
                Ok(Pressed::CopyMode)
            );
            assert_eq!(rig.cursor(), cursor_at(0, 1));
            assert_eq!(
                rig.press(None, &typed("d", modifiers)),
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
            typed("q", ALT),
            enter_key(),
        ];
        for key in &keys {
            assert_eq!(rig.press(None, key), Ok(Pressed::CopyMode), "{key:?}");
        }
        assert!(rig.terminal.keys.borrow().is_empty());
        assert_eq!(rig.cursor(), cursor_at(1, 1));
    }

    #[test]
    fn y_copies_the_selection_and_leaves_copy_mode() {
        let mut rig = rig(two_rows());
        rig.enter();
        rig.type_keys("0vey");
        assert_eq!(rig.copied(), vec!["baz".to_owned()]);
        assert_eq!(rig.cursor(), None);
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
        assert_eq!(rig.cursor(), cursor_at(1, 1));
    }

    #[test]
    fn y_on_a_selection_of_blanks_alone_keeps_what_the_clipboard_holds() {
        for keys in ["vly", "Vjy"] {
            let mut rig = rig(screen(4, &[hard(""), hard("")]));
            rig.enter();
            rig.type_keys(keys);
            assert!(rig.copied().is_empty(), "{keys}");
            assert!(rig.cursor().is_some(), "{keys}");
        }
    }

    #[test]
    fn blanks_around_the_text_selected_are_copied_with_it() {
        let mut rig = rig(screen(4, &[hard(""), hard("  a"), hard("")]));
        rig.enter();
        rig.type_keys("Vjjy");
        assert_eq!(rig.copied(), vec!["\n  a\n".to_owned()]);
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
            let a = typed("a", Modifiers::default());
            assert_eq!(rig.press(None, &a), Ok(Pressed::Terminal));
        }
    }

    #[test]
    fn a_selection_the_clipboard_refused_is_kept_in_copy_mode() {
        let mut rig = rig(two_rows());
        rig.enter();
        rig.type_keys("ve");
        rig.clipboard.borrow_mut().refuse_next = true;
        let y = typed("y", Modifiers::default());
        assert_eq!(
            rig.press(None, &y),
            Err(TerminalKeyFailed::Clipboard(Unreachable))
        );
        assert_eq!(rig.cursor(), cursor_at(1, 2));
        rig.type_keys("y");
        assert_eq!(rig.copied(), vec!["az".to_owned()]);
        assert_eq!(rig.cursor(), None);
    }

    #[test]
    fn leaving_ends_copy_mode_and_does_nothing_out_of_it() {
        let mut rig = rig(two_rows());
        rig.control.leave();
        rig.enter();
        rig.control.leave();
        rig.control.leave();
        assert_eq!(rig.cursor(), None);
    }
}
