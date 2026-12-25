//! Game metadata sources (Steam Store, optional IGDB) with local cache and client-side rate
//! limiting.
//!
//! Every source is queried directly from the user's machine: there is no GameDweller server.
//! Responses are cached in SQLite and the last known data is served when a source is
//! unavailable.

pub mod app_types;
mod companies;
pub mod dates;
pub mod error;
pub mod http;
pub mod igdb;
pub mod models;
pub mod rate_limit;
pub mod service;
pub mod steam;
pub mod text;

pub use app_types::SexualContent;
pub use error::{MetadataError, MetadataResult};
pub use models::*;
pub use service::{MAX_DLC, MetadataService};
