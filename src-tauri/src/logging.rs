//! File logging with daily rotation.

use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::EnvFilter;

use crate::error::StartupError;

/// Keeps the background log writer alive for the lifetime of the application.
pub struct LogGuard {
    _guard: WorkerGuard,
}

/// Number of daily log files kept on disk.
const MAX_LOG_FILES: usize = 14;

/// Environment variable overriding the log filter, e.g. `GAMEDWELLER_LOG=debug`.
const FILTER_ENV: &str = "GAMEDWELLER_LOG";

pub fn init(log_dir: &Path) -> Result<LogGuard, StartupError> {
    std::fs::create_dir_all(log_dir)?;
    let appender = Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix("gamedweller")
        .filename_suffix("log")
        .max_log_files(MAX_LOG_FILES)
        .build(log_dir)
        .map_err(|e| StartupError::Logging(e.to_string()))?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = EnvFilter::try_from_env(FILTER_ENV).unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
        .try_init()
        .map_err(|e| StartupError::Logging(e.to_string()))?;
    Ok(LogGuard { _guard: guard })
}
