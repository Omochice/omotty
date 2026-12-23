//! Where the text the user copies goes, and where the text they paste comes from.

/// The system clipboard.
pub trait Clipboard {
    /// Why the clipboard could not be used.
    type Error;

    /// Puts `text` on the clipboard in place of what it held.
    ///
    /// # Errors
    /// Fails when the clipboard cannot be reached.
    fn copy(&mut self, text: &str) -> Result<(), Self::Error>;

    /// The text on the clipboard, or `None` when it holds something other than text.
    ///
    /// # Errors
    /// Fails when the clipboard cannot be reached.
    fn paste(&mut self) -> Result<Option<String>, Self::Error>;
}
