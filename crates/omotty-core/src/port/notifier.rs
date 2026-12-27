//! How the app calls a user who is looking elsewhere.

/// What a notification says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// What happened, in one line.
    pub title: String,
    /// Where it happened and what the program said about it, on as many lines as there are parts.
    pub body: String,
}

/// The notifications of the desktop.
pub trait Notifier {
    /// Raises `notification`, without waiting for it to be shown.
    fn notify(&self, notification: &Notification);
}
