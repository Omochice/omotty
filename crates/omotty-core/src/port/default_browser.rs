//! How the app shows an address outside itself.

use crate::port::pages::Url;

/// The browser the machine opens addresses in.
pub trait DefaultBrowser {
    /// Shows `url` in the browser, without waiting for it.
    ///
    /// An address other than a web one is left alone.
    fn open(&self, url: &Url);
}
