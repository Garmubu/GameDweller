//! Sandboxie integration: detection and installation of Sandboxie Classic, disposable
//! test boxes driven with `SbieIni.exe` and `Start.exe`, and access to the processes and
//! messages of a box.
//!
//! Only features of the free Sandboxie core are used (standard boxes, Internet access
//! restriction, simulated administrator rights). The Sandboxie interface is never shown.

pub mod api;
pub mod config;
pub mod control;
pub mod error;
pub mod filter;
pub mod install;

pub use config::{BoxConfig, NetworkMode, box_name};
pub use control::{Sandboxie, StartOptions};
pub use error::{Result, SandboxError};
pub use install::{Edition, InstallerPin, SandboxieStatus, ServiceState, detect};
