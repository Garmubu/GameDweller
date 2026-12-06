//! Errors returned to the user interface.

use gd_core::CoreError;
use serde::Serialize;

/// Error sent to the frontend: a stable code (translated by the interface) and a
/// human-readable message.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
    pub code: String,
    pub message: String,
    /// Variable part of the message (host, status, message of a site...), inserted into the
    /// translated message by the interface.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl CommandError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: Option<String>) -> Self {
        self.detail = detail;
        self
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new("internal", message)
    }
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl From<CoreError> for CommandError {
    fn from(error: CoreError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}

impl From<gd_metadata::MetadataError> for CommandError {
    fn from(error: gd_metadata::MetadataError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}

impl From<gd_clients::ClientError> for CommandError {
    fn from(error: gd_clients::ClientError) -> Self {
        Self::new(error.code(), error.to_string()).with_detail(error.detail())
    }
}

impl From<gd_indexers::IndexerError> for CommandError {
    fn from(error: gd_indexers::IndexerError) -> Self {
        Self::new(error.code(), error.to_string()).with_detail(error.detail())
    }
}

impl From<gd_install::InstallError> for CommandError {
    fn from(error: gd_install::InstallError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}

impl From<gd_core::folders::FolderError> for CommandError {
    fn from(error: gd_core::folders::FolderError) -> Self {
        Self::new(error.code(), error.to_string()).with_detail(Some(error.detail()))
    }
}

impl From<tauri::Error> for CommandError {
    fn from(error: tauri::Error) -> Self {
        Self::internal(error.to_string())
    }
}

pub type CommandResult<T> = Result<T, CommandError>;

/// Errors that prevent the application from starting.
#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error("cannot resolve application folders: {0}")]
    Paths(#[from] tauri::Error),
    #[error("cannot initialise logging: {0}")]
    Logging(String),
    #[error("cannot initialise a service: {0}")]
    Service(String),
    #[error("cannot open the database: {0}")]
    Database(#[from] CoreError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
