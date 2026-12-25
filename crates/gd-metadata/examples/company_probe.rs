//! Maintainer tool: lists the games of publishers and studios, as the Discover page does.
//!
//! `cargo run -p gd-metadata --example company_probe -- "From Software" activision`

use std::sync::Arc;
use std::time::Instant;

use gd_core::Database;
use gd_core::secrets::MemoryStore;
use gd_metadata::{MetadataLanguage, MetadataService, SexualContent};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter("gd_metadata=debug")
        .init();
    let database = Database::in_memory().await?;
    let service = MetadataService::new(database, Arc::new(MemoryStore::default()))?;
    for name in std::env::args().skip(1) {
        let started = Instant::now();
        let found = service
            .search_company(&name, MetadataLanguage::French, SexualContent::Hidden)
            .await?;
        println!(
            "== {name}: {} games ({} hidden) of {:?} in {:?} (Steam: {:?})",
            found.items.len(),
            found.hidden,
            found.companies,
            started.elapsed(),
            found.steam
        );
        for game in &found.items {
            println!(
                "{:>9}  {}  {}",
                game.source_id,
                game.title,
                game.landscape.as_deref().unwrap_or("-")
            );
        }
    }
    Ok(())
}
