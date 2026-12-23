//! The system clipboard, reached through arboard.

use omotty_core::port::clipboard::Clipboard;

/// The system clipboard, reached on the first copy and held after it.
// Reached on the first copy rather than at start, so that a clipboard out of reach fails that copy rather than the app.
// Held rather than dropped after each copy, because on X11 the text copied goes away with the clipboard that set it.
#[derive(Default)]
pub struct SystemClipboard(Option<arboard::Clipboard>);

impl Clipboard for SystemClipboard {
    type Error = arboard::Error;

    fn copy(&mut self, text: &str) -> Result<(), arboard::Error> {
        let clipboard = match &mut self.0 {
            Some(clipboard) => clipboard,
            none => none.insert(arboard::Clipboard::new()?),
        };
        clipboard.set_text(text)
    }
}
