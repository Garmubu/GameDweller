use thiserror::Error;

/// Errors raised by the core crate.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),

    #[error("database migration error: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),

    #[error("invalid JSON data: {0}")]
    Json(#[from] serde_json::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("secret storage error: {0}")]
    Secret(String),

    #[error("{0} not found")]
    NotFound(String),

    #[error("{0} already exists")]
    AlreadyExists(String),

    #[error("invalid value: {0}")]
    Invalid(String),
}

impl CoreError {
    /// Stable machine-readable code, used by the user interface to pick a translated message.
    pub fn code(&self) -> &'static str {
        match self {
            CoreError::Database(_) | CoreError::Migration(_) => "core.database",
            CoreError::Json(_) => "core.json",
            CoreError::Io(_) => "core.io",
            CoreError::Secret(_) => "core.secret",
            CoreError::NotFound(_) => "core.not_found",
            CoreError::AlreadyExists(_) => "core.already_exists",
            CoreError::Invalid(_) => "core.invalid",
        }
    }
}

pub type CoreResult<T> = Result<T, CoreError>;
