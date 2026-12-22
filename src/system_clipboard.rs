//! The system clipboard, reached through arboard.

use omotty_core::port::clipboard::Clipboard;

/// The system clipboard, reached on the first use and held after it.
// Reached on the first use rather than at start, so that a clipboard out of reach fails that copy or paste rather than the app.
// Held rather than dropped after each copy, because on X11 the text copied goes away with the clipboard that set it.
#[derive(Default)]
pub struct SystemClipboard(Option<arboard::Clipboard>);

impl SystemClipboard {
    fn reach(&mut self) -> Result<&mut arboard::Clipboard, arboard::Error> {
        Ok(match &mut self.0 {
            Some(clipboard) => clipboard,
            none => none.insert(arboard::Clipboard::new()?),
        })
    }
}

impl Clipboard for SystemClipboard {
    type Error = arboard::Error;

    fn copy(&mut self, text: &str) -> Result<(), arboard::Error> {
        self.reach()?.set_text(text)
    }

    fn paste(&mut self) -> Result<Option<String>, arboard::Error> {
        match self.reach()?.get_text() {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(err) => Err(err),
        }
    }
}
