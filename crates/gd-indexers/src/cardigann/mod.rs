//! Port of Prowlarr's Cardigann engine (through cinearr): runs the YAML indexer definitions
//! published by the Prowlarr project without site-specific code.
//!
//! Definitions are data: templates read only the variables given to them, selectors and
//! filters only transform text, and requests stay on the site chosen by the user.

pub mod categories;
pub mod dates;
pub mod definition;
pub mod dom;
pub mod engine;
pub mod filters;
pub mod http;
pub mod json;
pub mod selector;
pub mod template;
pub mod urls;
pub mod yaml;

#[cfg(test)]
mod engine_tests;

use std::collections::HashMap;
use std::sync::Arc;

pub use definition::{Definition, SettingsField, parse_definition};
pub use engine::{DownloadResult, EngineError, Query, Release};

/// An indexer of the catalog using the network.
pub type CardigannIndexer = engine::Indexer<http::HttpTransport>;

/// Opens a site of the catalog with the user's settings (secrets included, kept in memory
/// only). `base_url` is the chosen address, empty for the first link of the definition.
pub fn open(
    id: i64,
    name: &str,
    definition: Arc<Definition>,
    settings: HashMap<String, String>,
    base_url: &str,
) -> Result<CardigannIndexer, String> {
    let transport = http::HttpTransport::new()?;
    Ok(engine::Indexer::new(
        id, name, definition, settings, base_url, transport,
    ))
}
