//! The user's desktop around the app's window, as far as the app reaches out to it.

use crate::port::default_browser::DefaultBrowser;
use crate::port::editor::Editor;
use crate::port::notifier::Notifier;

/// What the app asks of the desktop it runs on.
pub struct Desktop {
    /// Where a page the user wants outside the app is shown.
    pub browser: Box<dyn DefaultBrowser>,
    /// How the user is called when they look elsewhere.
    pub notifier: Box<dyn Notifier>,
    /// What the text of a page's field is edited in.
    pub editor: Box<dyn Editor>,
}
