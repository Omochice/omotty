//! How the app opens the web pages it shows, and what it asks of them.

// Re-exported so that the binary names the type the port speaks without depending on the crate for it, which would rewrite the lock file.
pub use url::Url;

use crate::domain::geometry::Point;
use crate::domain::key_stroke::KeyStroke;
use crate::domain::pane_id::PaneId;
pub use crate::domain::scroll::Scroll;

/// A web page shown in one column.
///
/// Positions are in device pixels from the page's top-left corner.
pub trait Page {
    /// The title the page gives itself, once it has one.
    fn title(&self) -> Option<String>;

    /// The address the page is at or on its way to, once one is known.
    fn url(&self) -> Option<Url>;

    /// Whether nothing of what the page loads is there yet, also when it is loaded again.
    fn waits_for_document(&self) -> bool;

    /// How often the page began to load since it was opened, also when it was loaded again.
    fn loads(&self) -> u64;

    /// Loads `url` in place of the page.
    fn load(&self, url: Url);

    /// Goes back in the page's history.
    fn back(&self);

    /// Goes forward in the page's history.
    fn forward(&self);

    /// Loads the page again.
    fn reload(&self);

    /// Scrolls whatever scrolls at the middle of the page.
    fn scroll(&self, by: Scroll);

    /// Hands a key going down or up to the page as it is.
    fn key(&self, stroke: &KeyStroke);

    /// Clicks with the primary button at `at`.
    fn click(&self, at: Point);

    /// Asks the page where its clickable elements are; the answer arrives as [`crate::port::event::AppEvent::Clickables`] carrying `request`.
    fn find_clickables(&self, request: ClickablesRequest);

    /// Finds and selects the first match of `text` on the page.
    fn find(&self, text: &str);

    /// Selects the next match of the last find.
    fn next_match(&self);

    /// Selects the previous match of the last find.
    fn previous_match(&self);

    /// Whether something on the page that takes text holds the focus.
    fn editing(&self) -> bool;

    /// Takes the focus away from whatever on the page takes text.
    fn leave_editing(&self);

    /// Asks the page for the text of the field that holds the focus; the answer arrives as [`crate::port::event::AppEvent::FieldRead`] carrying `request`.
    fn read_field(&self, request: FieldRequest);

    /// Puts `text` in the field read for `request`, unless that holds another text by now; the page answers with [`crate::port::event::AppEvent::FieldWritten`], carrying `request`, or never when it does not answer any more.
    ///
    /// The field gains the focus when `focus` is set, and whatever on the page has it keeps it otherwise.
    fn write_field(&self, request: FieldRequest, text: &str, focus: bool);
}

/// What became of a text a page was given for one of its fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldOutcome {
    /// The text is in the field, as far as the page tells.
    Taken,
    /// The field no longer holds the text it was read with, and was left alone.
    Changed,
    /// The field is gone, or its page did not let the text in.
    Refused,
}

/// Which request for a page's clickables an answer belongs to, so that an answer to an earlier request can be told from the latest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClickablesRequest(u64);

impl ClickablesRequest {
    /// The request made after this one.
    pub(crate) fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Which request for the text of a field an answer belongs to, and which field a text is to go back to.
// The page alone does not say which field, as it can show another document by then, or one from its history in which a field was read before.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FieldRequest(u64);

impl FieldRequest {
    /// The request made after this one.
    pub(crate) fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Opens and closes the pages of a window.
pub trait Pages {
    /// The pages opened.
    type Page: Page;
    /// Why a page could not be opened.
    type Error;

    /// Opens a page loading `url`, whose events name `pane`.
    ///
    /// # Errors
    /// Fails when the page cannot be opened.
    fn open(&mut self, pane: PaneId, url: Url) -> Result<Self::Page, Self::Error>;

    /// Opens the page that `opener` asked for with [`crate::port::event::AppEvent::PageRequested`], whose events name `pane`.
    ///
    /// Returns `None` when the page cannot be opened, or when `opener` no longer asks; a script waiting for the page in `opener` is told that none opened.
    fn open_requested(&mut self, pane: PaneId, opener: &Self::Page) -> Option<Self::Page>;

    /// Ends `page`, once its column has closed.
    fn close(&mut self, page: Self::Page);
}
