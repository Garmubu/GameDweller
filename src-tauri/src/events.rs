//! Names of the events emitted to the interface.

/// A game was added, removed or updated. Payload: game id.
pub const LIBRARY_CHANGED: &str = "library-changed";

/// Downloads changed (progress, state…). Payload: the list of downloads, or nothing.
pub const DOWNLOADS_CHANGED: &str = "downloads-changed";

/// A security report was created or finished. Payload: game id.
pub const SECURITY_CHANGED: &str = "security-changed";

/// Progress of an installation. Payload: [`crate::installation::InstallStatus`].
pub const INSTALL_PROGRESS: &str = "install-progress";

/// An installation ended. Payload: [`crate::installation::InstallFinished`].
pub const INSTALL_FINISHED: &str = "install-finished";

/// A game started or stopped. Payload: [`crate::launcher::GameRunning`].
pub const GAME_RUNNING: &str = "game-running";

/// Indexers were added, changed or deleted. Payload: indexer id.
pub const INDEXERS_CHANGED: &str = "indexers-changed";

/// The categories of the catalog definitions (games or not) are known.
pub const DEFINITIONS_INDEXED: &str = "definitions-indexed";

/// A game added before its release came out (payload: `{ id, title }`).
pub const GAME_RELEASED: &str = "game-released";

/// A newer version of an installed game was found (payload: `{ id, title, version }`).
pub const UPDATE_FOUND: &str = "update-found";

/// Progress of the search of the updates. Payload: [`crate::updates::UpdateStatus`].
pub const UPDATES_CHANGED: &str = "updates-changed";

/// The analysis of the games folder started or finished (payload: the report).
pub const SCAN_CHANGED: &str = "scan-changed";

/// The state of the sandbox tests changed. Payload: list of
/// [`crate::testing::TestStatus`].
pub const TESTS_CHANGED: &str = "tests-changed";

/// The Sandboxie status may have changed.
pub const SANDBOXIE_CHANGED: &str = "sandboxie-changed";

/// The installation of a component of Windows started, progressed or ended. Payload:
/// [`crate::prerequisites::PrerequisiteProgress`], or nothing at the end.
pub const PREREQUISITES_CHANGED: &str = "prerequisites-changed";
