//! Release type detection, extraction, installation and main executable detection.
//!
//! This crate is shared by the application and by the probe that runs inside the
//! sandbox, so that the test reproduces the real installation.

pub mod detect;
pub mod error;
pub mod executables;
pub mod extract;
pub mod fsops;
pub mod gog;
pub mod install;
pub mod installer;
pub mod platform;
pub mod progress;
pub mod uninstall;

pub use detect::{Detected, InstallerKind, detect};
pub use error::{InstallError, Result};
pub use executables::{ExeCandidate, ExeSelection, find_executables};
pub use install::{
    ArchivePassword, InstallOutcome, InstallPreview, InstallRequest, install, preview,
};
pub use installer::InstallMode;
pub use progress::{Observer, Phase, Progress};
