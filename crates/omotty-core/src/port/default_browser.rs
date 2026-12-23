//! How the app shows an address outside itself.

use crate::port::pages::Url;

/// The browser the machine opens addresses in.
pub trait DefaultBrowser {
    /// Shows `url`, an address on the web, in the browser, without waiting for it.
    fn open(&self, url: &Url);
}
