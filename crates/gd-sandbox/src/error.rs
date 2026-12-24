//! Sandboxie integration errors.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    #[error("Sandboxie is not installed")]
    NotInstalled,
    #[error("the Sandboxie service is not running")]
    ServiceStopped,
    #[error("the Sandboxie installer is not bundled with this build")]
    InstallerMissing,
    #[error(
        "the Sandboxie installer does not match its checksum (expected {expected}, got {actual})"
    )]
    InstallerChecksum { expected: String, actual: String },
    #[error("the Sandboxie installation was refused or failed: {0}")]
    InstallFailed(String),
    #[error("invalid box name: {0}")]
    InvalidBoxName(String),
    #[error("{program} failed: {message}")]
    Command { program: String, message: String },
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("the operation did not finish in time")]
    Timeout,
    #[error("the Sandboxie interface could not be loaded: {0}")]
    Api(String),
    #[error("the network filter of Sandboxie could not be turned on")]
    FilterUnavailable,
    #[error("this operation is only available on Windows")]
    Unsupported,
}

impl SandboxError {
    /// Stable code used by the interface to pick a translated message.
    pub fn code(&self) -> &'static str {
        match self {
            SandboxError::NotInstalled => "sandbox_not_installed",
            SandboxError::ServiceStopped => "sandbox_service_stopped",
            SandboxError::InstallerMissing => "sandbox_installer_missing",
            SandboxError::InstallerChecksum { .. } => "sandbox_installer_checksum",
            SandboxError::InstallFailed(_) => "sandbox_install_failed",
            SandboxError::InvalidBoxName(_) => "sandbox_invalid_box",
            SandboxError::Command { .. } => "sandbox_command",
            SandboxError::Io { .. } => "sandbox_io",
            SandboxError::Timeout => "sandbox_timeout",
            SandboxError::Api(_) => "sandbox_api",
            SandboxError::FilterUnavailable => "sandbox_filter",
            SandboxError::Unsupported => "sandbox_unsupported",
        }
    }

    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        SandboxError::Io {
            path: path.into(),
            source,
        }
    }
}

pub type Result<T> = std::result::Result<T, SandboxError>;
