//! Installation errors.

use std::path::{Path, PathBuf};

/// Errors raised while installing a release.
#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("no installer, archive, disc image or game files were found in {0}")]
    NothingToInstall(PathBuf),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("the archive {path} could not be read: {message}")]
    Archive { path: PathBuf, message: String },
    #[error("the archive {0} is protected by a password")]
    PasswordProtected(PathBuf),
    #[error("an archive entry points outside of the destination folder: {0}")]
    UnsafePath(String),
    #[error("not enough free space: {needed} bytes needed, {available} bytes available")]
    NotEnoughSpace { needed: u64, available: u64 },
    #[error("the archives are nested too deeply")]
    TooDeep,
    #[error("the installer could not be started: {0}")]
    Launch(String),
    #[error("the installer requires administrator rights")]
    ElevationRequired,
    #[error("the administrator rights request was refused")]
    ElevationRefused,
    #[error("the installer exited with code {0}")]
    InstallerFailed(i64),
    #[error("the installer did not finish in time")]
    Timeout,
    #[error("the installation was cancelled")]
    Cancelled,
    #[error("the disc image could not be mounted: {0}")]
    Mount(String),
    #[error("a disc image cannot be tested in the sandbox")]
    DiscImageInSandbox,
    #[error("the password of the archive {0} is wrong")]
    WrongPassword(PathBuf),
    #[error("the files of {0} do not match the installed game")]
    NoMatch(PathBuf),
    #[error("a file of {0} is used by another program")]
    InUse(PathBuf),
    #[error("the previous version could not be restored: {0}")]
    RestoreFailed(String),
    #[error("this operation is only available on Windows")]
    Unsupported,
}

impl InstallError {
    /// Stable code used by the interface to pick a translated message.
    pub fn code(&self) -> &'static str {
        match self {
            InstallError::NothingToInstall(_) => "install_nothing",
            InstallError::Io { .. } => "install_io",
            InstallError::Archive { .. } => "install_archive",
            InstallError::PasswordProtected(_) => "install_password",
            InstallError::UnsafePath(_) => "install_unsafe_path",
            InstallError::NotEnoughSpace { .. } => "install_no_space",
            InstallError::TooDeep => "install_too_deep",
            InstallError::Launch(_) => "install_launch",
            InstallError::ElevationRequired => "install_elevation_required",
            InstallError::ElevationRefused => "install_elevation_refused",
            InstallError::InstallerFailed(_) => "install_failed",
            InstallError::Timeout => "install_timeout",
            InstallError::Cancelled => "install_cancelled",
            InstallError::Mount(_) => "install_mount",
            InstallError::DiscImageInSandbox => "install_iso_sandbox",
            InstallError::WrongPassword(_) => "install_wrong_password",
            InstallError::NoMatch(_) => "install_no_match",
            InstallError::InUse(_) => "install_in_use",
            InstallError::RestoreFailed(_) => "install_restore_failed",
            InstallError::Unsupported => "install_unsupported",
        }
    }

    /// File concerned by the error, when there is one.
    pub fn path(&self) -> Option<&Path> {
        match self {
            InstallError::Io { path, .. }
            | InstallError::Archive { path, .. }
            | InstallError::PasswordProtected(path)
            | InstallError::WrongPassword(path)
            | InstallError::NoMatch(path)
            | InstallError::InUse(path)
            | InstallError::NothingToInstall(path) => Some(path),
            _ => None,
        }
    }

    /// Underlying message (archive reader, system), without the path.
    pub fn detail(&self) -> Option<String> {
        match self {
            InstallError::Io { source, .. } => Some(source.to_string()),
            InstallError::Archive { message, .. }
            | InstallError::Launch(message)
            | InstallError::RestoreFailed(message)
            | InstallError::Mount(message) => Some(message.clone()),
            InstallError::InstallerFailed(code) => Some(code.to_string()),
            _ => None,
        }
    }

    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        InstallError::Io {
            path: path.into(),
            source,
        }
    }
}

pub type Result<T> = std::result::Result<T, InstallError>;
