//! How the app opens the web pages it shows, and what it asks of them.

// Re-exported so that the binary names the type the port speaks without depending on the crate for it, which would rewrite the lock file.
pub use url::Url;

use crate::domain::geometry::Point;
use crate::domain::key_stroke::KeyStroke;
use crate::domain::pane_id::PaneId;

/// How far a page is asked to scroll, in steps the page sizes itself, because only it knows its height and its CSS pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    /// Down by one step, as `j` does.
    StepDown,
    /// Up by one step, as `k` does.
    StepUp,
    /// Down by half the page's height.
    HalfPageDown,
    /// Up by half the page's height.
    HalfPageUp,
    /// To the top.
    Top,
    /// To the bottom.
    Bottom,
}

/// A web page shown in one column.
///
/// Positions are in device pixels from the page's top-left corner.
pub trait Page {
    /// The title the page gives itself, once it has one.
    fn title(&self) -> Option<String>;

    /// The address the page is at, once it has one.
    fn url(&self) -> Option<Url>;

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

    /// Asks the page where its clickable elements are; the answer arrives as [`crate::port::event::AppEvent::Clickables`].
    fn find_clickables(&self);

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

    /// Ends `page`, once its column has closed.
    fn close(&mut self, page: Self::Page);
}
