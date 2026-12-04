//! Names of the events emitted to the interface.

/// A game was added, removed or updated. Payload: game id.
pub const LIBRARY_CHANGED: &str = "library-changed";

/// Downloads changed (progress, state…). Payload: the list of downloads, or nothing.
pub const DOWNLOADS_CHANGED: &str = "downloads-changed";

/// A security report was created or finished. Payload: game id.
pub const SECURITY_CHANGED: &str = "security-changed";
