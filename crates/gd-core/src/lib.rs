//! GameDweller core library.
//!
//! This crate owns the domain models, the SQLite database (schema migrations and
//! repositories), the activity log, the persisted settings and the access to secrets
//! stored in the Windows Credential Manager. It has no dependency on Tauri so that all
//! business rules can be tested in isolation.

pub mod activity;
pub mod builtin_torrents;
pub mod components;
pub mod crossseed;
pub mod db;
pub mod download_clients;
pub mod downloads;
pub mod error;
pub mod folders;
pub mod games;
pub mod indexers;
pub mod installations;
pub mod metadata_cache;
pub mod pace;
pub mod protected_releases;
pub mod releases;
pub mod secrets;
pub mod security_reports;
pub mod settings;
#[cfg(test)]
mod test_support;
pub mod time;
pub mod updates;
pub mod version;

pub use db::Database;
pub use error::{CoreError, CoreResult};
