//! Where the text the user copies goes.

/// The system clipboard.
pub trait Clipboard {
    /// Why text could not be put on the clipboard.
    type Error;

    /// Puts `text` on the clipboard in place of what it held.
    ///
    /// # Errors
    /// Fails when the clipboard cannot be reached.
    fn copy(&mut self, text: &str) -> Result<(), Self::Error>;
}
