//! The machine the app runs on, looked up from the OS.

use omotty_core::domain::working_dir::Locality;

/// The machine the app runs on now.
pub fn current() -> Locality {
    Locality {
        home: std::env::home_dir(),
        host: gethostname::gethostname().to_string_lossy().into_owned(),
    }
}
