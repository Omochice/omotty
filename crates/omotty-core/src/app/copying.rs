//! Copy mode as the user works it, by keys alone.

use crate::domain::copy_mode::CopyMode;
use crate::domain::copy_mode_keys::{CopyCommand, CopyKeys};
use crate::domain::key_input::KeyInput;
use crate::domain::screen_text::ScreenText;
use crate::domain::sequences::Typing;
use crate::port::clipboard::Clipboard;

/// A copy mode under way and the keys typed in it.
#[derive(Debug)]
pub struct Copying {
    mode: CopyMode,
    typing: Typing,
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
        }
    }

    /// Does what a key press asks for by `keys`, if anything.
    ///
    /// # Errors
    /// Fails when the selection cannot be put on `clipboard`, which leaves the selection as it was.
    pub fn key<C: Clipboard>(
        &mut self,
        keys: &CopyKeys,
        input: &KeyInput,
        clipboard: &mut C,
    ) -> Result<After, C::Error> {
        match keys.command(&mut self.typing, input) {
            Some(CopyCommand::Go(motion)) => self.mode.go(motion),
            Some(CopyCommand::Select(kind)) => self.mode.toggle_selection(kind),
            Some(CopyCommand::Copy) => {
                // Blanks alone come out as no text, and copying that would only throw away what the clipboard holds.
                let text = self.mode.selected_text().filter(|text| !text.is_empty());
                if let Some(text) = text {
                    clipboard.copy(&text)?;
                    return Ok(After::Leave);
                }
            }
            Some(CopyCommand::Leave) => return Ok(After::Leave),
            None => {}
        }
        Ok(After::Stay)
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
