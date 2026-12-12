//! How the app opens the terminals it shows.

/// Where a terminal gets its daemon session from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// A new session, tagged as omotty's.
    Create,
    /// The existing session with this id.
    Attach(u128),
}
