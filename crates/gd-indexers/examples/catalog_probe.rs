//! Maintainer tool: downloads the definition catalog and runs a search on some sites.
//!
//! `cargo run -p gd-indexers --example catalog_probe -- <keywords> <definition id>...`

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use gd_indexers::cardigann::{self, Query};
use gd_indexers::catalog::Repository;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter("gd_indexers=debug")
        .init();
    let mut args = std::env::args().skip(1);
    let keywords = args.next().unwrap_or_else(|| "Portal".to_owned());
    let ids: Vec<String> = args.collect();
    let dir = std::env::temp_dir().join("gd-catalog-probe");
    let repository = Repository::new(&dir)?;
    let started = Instant::now();
    let listing = repository.list().await?;
    println!(
        "catalog: {} definitions in {:?} (warning: {:?})",
        listing.definitions.len(),
        started.elapsed(),
        listing.warning
    );
    let started = Instant::now();
    repository.build_games_index().await;
    let listing = repository.list().await?;
    let games: Vec<&str> = listing
        .definitions
        .iter()
        .filter(|d| d.games == Some(true))
        .map(|d| d.id.as_str())
        .collect();
    println!(
        "games index: {} of {} read in {:?}, {} sites with games",
        listing.games_indexed,
        listing.definitions.len(),
        started.elapsed(),
        games.len()
    );
    for id in ids {
        let definition = match repository.get(&id).await {
            Ok(definition) => definition,
            Err(error) => {
                println!("[{id}] definition error: {error}");
                continue;
            }
        };
        let site = cardigann::open(0, "", Arc::new(definition), HashMap::new(), "")?;
        let started = Instant::now();
        let result = site
            .search(&Query {
                keywords: keywords.clone(),
                categories: vec![4050],
            })
            .await;
        match result {
            Ok(releases) => {
                println!(
                    "[{id}] {} results in {:?}",
                    releases.len(),
                    started.elapsed()
                );
                for release in releases.iter().take(3) {
                    println!(
                        "    {} | size {:?} | seeders {:?} | peers {:?} | date {:?} | link {} | magnet {} | cats {:?}",
                        release.title,
                        release.size,
                        release.seeders,
                        release.peers,
                        release.published,
                        release.download_url.is_some(),
                        release.magnet.is_some(),
                        release.categories
                    );
                }
                if let Some(first) = releases.first() {
                    let link = first
                        .download_url
                        .clone()
                        .or_else(|| first.magnet.clone())
                        .unwrap_or_default();
                    match site.download(&link).await {
                        Ok(cardigann::DownloadResult::Torrent(bytes)) => {
                            println!("    download: .torrent of {} bytes", bytes.len());
                        }
                        Ok(cardigann::DownloadResult::Magnet(magnet)) => {
                            println!("    download: magnet {}", &magnet[..magnet.len().min(60)]);
                        }
                        Err(error) => {
                            println!("    download error: {error}");
                            show_page(&link).await;
                        }
                    }
                }
            }
            Err(error) => {
                println!(
                    "[{id}] error after {:?}: {error} ({})",
                    started.elapsed(),
                    error.code()
                );
                if let Some(link) = definition_link(&repository, &id).await {
                    show_page(&link).await;
                }
            }
        }
    }
    Ok(())
}

async fn definition_link(repository: &Repository, id: &str) -> Option<String> {
    repository.get(id).await.ok()?.links.first().cloned()
}

/// Prints the status, server and the start of a page (diagnosis of failures).
async fn show_page(url: &str) {
    let client = reqwest::Client::builder()
        .user_agent("GameDweller/0.2.0")
        .build();
    let Ok(client) = client else { return };
    match client.get(url).send().await {
        Ok(response) => {
            let status = response.status();
            let server = response
                .headers()
                .get("server")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            let body = response.text().await.unwrap_or_default();
            let name: String = url
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .take(80)
                .collect();
            let _ = std::fs::create_dir_all("probe-pages");
            let _ = std::fs::write(format!("probe-pages/{name}.html"), &body);
            let title = body
                .find("<title>")
                .map(|i| body[i..].chars().take(80).collect::<String>())
                .unwrap_or_default();
            println!(
                "    page {url}: {status} server={server} len={} {title}",
                body.len()
            );
            for marker in [
                "itemdown",
                "cf_chl_opt",
                "challenge-platform",
                "Just a moment",
            ] {
                if let Some(i) = body.find(marker) {
                    let start = body[..i]
                        .char_indices()
                        .rev()
                        .nth(200)
                        .map_or(0, |(p, _)| p);
                    let end: String = body[start..].chars().take(450).collect();
                    println!("    [{marker}] ...{}...", end.replace('\n', " "));
                }
            }
        }
        Err(error) => println!("    page {url}: {error}"),
    }
}
