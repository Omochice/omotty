//! How the app opens the terminals it shows, and what it asks of them.

use std::path::PathBuf;

use crate::domain::font_size::FontSize;
use crate::domain::key_stroke::KeyStroke;
use crate::domain::links::Link;
use crate::domain::mouse_report::MouseReport;
use crate::domain::pane_id::PaneId;
use crate::domain::screen_text::ScreenText;
use crate::domain::scroll::{PromptJump, Scroll};

/// Where a terminal gets its daemon session from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// A new session, tagged as omotty's.
    Create {
        /// The directory its shell starts in, or nothing for the directory the daemon runs in.
        cwd: Option<PathBuf>,
    },
    /// A new session, tagged as omotty's, that runs a command in place of a shell.
    Run {
        /// The directory the command starts in.
        cwd: PathBuf,
        /// What runs.
        command: Command,
    },
    /// The existing session with this id.
    Attach(u128),
}

/// A program and what it is started with, which no shell reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// The program, as a path or as a name looked up in `PATH`.
    pub program: String,
    /// The arguments after the program's name.
    pub args: Vec<String>,
}

/// How a terminal came to follow its session no longer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEnd {
    /// Its shell exited, or the command it ran in place of one.
    Exited {
        /// Whether the program said that it failed, as far as is known.
        failed: bool,
    },
    /// It lost the session, though its shell did not exit as far as is known.
    Lost(Lost),
}

/// A terminal's session as the terminal lost it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lost {
    /// What happened, for the user to read.
    pub reason: String,
    /// Whether the daemon may still have the session, so that attaching to it again is worth a try.
    pub may_go_on: bool,
}

/// Text too long for a terminal to take in one paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasteTooLong;

/// Everything a terminal showed, its screen included.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    /// The rows from the oldest to the bottom of the screen.
    pub text: ScreenText,
    /// How many of the rows lie under those shown, as a terminal scrolled back has them.
    pub below: usize,
}

/// What the program in a terminal has made of the terminal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modes {
    /// Whether it draws on the alternate screen, which keeps nothing of what it showed before.
    pub alternate_screen: bool,
    /// Whether it asked to be told of the mouse.
    pub mouse: bool,
}

/// A key that scrolls in pagers and editors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PagerKey {
    /// The up arrow.
    LineUp,
    /// The down arrow.
    LineDown,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
}

/// A terminal shown in one column.
pub trait Terminal {
    /// The daemon's id for the session shown, once the daemon has created it or attached to it.
    fn session(&self) -> Option<u128>;

    /// What the program has made of the terminal, as far as is known by now.
    fn modes(&self) -> Modes;

    /// Whether what it showed before is on screen rather than the rows its program has now, as far as is known by now.
    fn scrolled_back(&self) -> bool;

    /// Writes the bytes a key press stands for into the PTY.
    fn key(&self, stroke: &KeyStroke);

    /// Presses `key` for the user, `times` times.
    fn press_pager_key(&self, key: PagerKey, times: u32);

    /// Tells the program what the mouse did, as far as it asked to hear of that.
    fn report_mouse(&self, report: MouseReport);

    /// Gives `text` to the program as pasted rather than typed, which programs that care are told of.
    ///
    /// # Errors
    /// Fails when `text` is too long, which leaves all of it out rather than cutting it short.
    fn paste(&self, text: String) -> Result<(), PasteTooLong>;

    /// Scrolls through what the terminal showed before, whose bottom is the screen as the program has it now.
    ///
    /// A scrolled terminal stays where it is while the program goes on writing, and only scrolling to the bottom has it follow the program again.
    fn scroll(&self, scroll: Scroll);

    /// Scrolls by `lines`, up into what the terminal showed before when positive and back down when negative, as [`Self::scroll`] does.
    fn scroll_lines(&self, lines: i32);

    /// Scrolls to another prompt of the shell, or stays when there is none that way or the shell does not tell where its prompts are.
    fn jump_to_prompt(&self, jump: PromptJump);

    /// The text on the screen as it is now, for a copy mode to move over or links to be picked from.
    ///
    /// The terminal keeps the picture of that very screen to show meanwhile, so that what is picked out of the text is what the user sees.
    fn snapshot(&mut self) -> ScreenText;

    /// The links the program marked as such in the snapshot taken last, from the top.
    fn marked_links(&self) -> Vec<Link>;

    /// Starts reading everything the terminal showed, which arrives as [`AppEvent::HistoryRead`](crate::port::event::AppEvent::HistoryRead), or never when it cannot be read.
    // Told of rather than waited for, because thousands of rows take longer to come than a frame may take.
    fn read_history(&self);

    /// The history read last, or `None` when none was read since the last call or the screen has another size by now.
    ///
    /// One asked for before the last snapshot is never handed over, as it may lack what the snapshot shows.
    ///
    /// From here on the picture under a copy mode is that of the rows the copy mode has on screen, counted from the top of this history.
    fn take_history(&mut self) -> Option<History>;

    /// Goes on with the screen as it is now, as the session tells nothing more.
    ///
    /// From here on the size of the terminal takes nothing away of what it shows, and what no longer fits can be scrolled to and read like what a session showed before.
    fn keep_screen(&mut self);

    /// Goes on with the screen as [`Self::keep_screen`] does, and starts reading everything the session showed to go on with that instead.
    ///
    /// Whether that worked out is told with [`AppEvent::HistoryKept`](crate::port::event::AppEvent::HistoryKept), until when the daemon has to have the session.
    /// A history asked for with [`Self::read_history`] and not taken yet never arrives, and one asked for from here on has to be asked for again after [`Self::take_up_history`].
    fn keep_history(&mut self);

    /// Goes on with the history that [`Self::keep_history`] read, if it could be read, leaving on screen what is.
    fn take_up_history(&mut self);

    /// Draws the text in `font_size` from now on, with as many rows and columns as then fit.
    ///
    /// A picture kept for a copy mode is lost.
    fn set_font_size(&mut self, font_size: FontSize);
}

/// Opens and ends the terminals of a window.
///
/// Dropping a terminal leaves its session running, to be attached to again.
pub trait Terminals {
    /// The terminals opened.
    type Terminal: Terminal;
    /// Why a terminal could not be opened.
    type Error;

    /// Opens a terminal with text of `font_size` whose session starts as `start` says and whose events name `pane`.
    ///
    /// # Errors
    /// Fails when the terminal cannot be opened.
    fn open(
        &mut self,
        pane: PaneId,
        start: Start,
        font_size: FontSize,
    ) -> Result<Self::Terminal, Self::Error>;

    /// Ends `session` and its shell.
    fn destroy(&mut self, session: u128);

    /// Ends the session of `terminal` and its shell as soon as it is known which one that is.
    fn destroy_once_known(&mut self, terminal: Self::Terminal);
}
