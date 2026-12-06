//! Indexers on the application side: sites of the catalog opened with their settings (the
//! secret ones read from the Windows Credential Manager), search targets and download links.

use std::collections::HashMap;
use std::sync::Arc;

use gd_core::indexers::{Indexer, KIND_CARDIGANN};
use gd_core::secrets::names;
use gd_indexers::cardigann::{self, CardigannIndexer, DownloadResult};
use gd_indexers::download::{TorrentPayload, fetch_torrent};
use gd_indexers::links::restore_api_key;
use gd_indexers::search::{SearchTarget, Source};
use gd_indexers::torznab::TorznabConfig;
use tokio::sync::Mutex;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Catalog sites already opened: they keep their session cookies between searches.
#[derive(Default)]
pub struct CardigannCache {
    open: Mutex<HashMap<i64, Arc<CardigannIndexer>>>,
}

impl CardigannCache {
    /// Forgets an indexer after a change of its settings.
    pub async fn forget(&self, id: i64) {
        self.open.lock().await.remove(&id);
    }
}

/// API key of a Torznab feed.
pub fn api_key_of(state: &AppState, indexer: &Indexer) -> CommandResult<Option<String>> {
    match &indexer.api_key_ref {
        Some(reference) => Ok(state.secrets.get(reference)?),
        None => Ok(None),
    }
}

/// Torznab settings of a feed.
pub fn torznab_config(state: &AppState, indexer: &Indexer) -> CommandResult<TorznabConfig> {
    Ok(TorznabConfig {
        url: indexer.url.clone(),
        api_key: api_key_of(state, indexer)?,
        categories: indexer.categories.clone(),
    })
}

/// Secret settings of a catalog site.
pub fn secrets_of(state: &AppState, indexer: &Indexer) -> CommandResult<HashMap<String, String>> {
    let mut secrets = HashMap::new();
    for field in &indexer.secret_fields {
        if let Some(value) = state
            .secrets
            .get(&names::indexer_setting(indexer.id, field))?
        {
            secrets.insert(field.clone(), value);
        }
    }
    Ok(secrets)
}

/// Opens a site of the catalog with explicit settings (secrets included).
pub async fn open_site(
    state: &AppState,
    id: i64,
    name: &str,
    definition_id: &str,
    settings: HashMap<String, String>,
    base_url: &str,
) -> CommandResult<CardigannIndexer> {
    let definition = state.catalog.get(definition_id).await?;
    cardigann::open(id, name, Arc::new(definition), settings, base_url)
        .map_err(|e| CommandError::new("indexer.network", e))
}

/// The opened site of a catalog indexer (kept for its session).
pub async fn cardigann_indexer(
    state: &AppState,
    indexer: &Indexer,
) -> CommandResult<Arc<CardigannIndexer>> {
    if let Some(open) = state.cardigann.open.lock().await.get(&indexer.id) {
        return Ok(Arc::clone(open));
    }
    let definition_id = indexer
        .definition_id
        .clone()
        .ok_or_else(|| CommandError::new("catalog.not_found", "This indexer has no definition."))?;
    let mut settings: HashMap<String, String> = indexer
        .settings
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    settings.extend(secrets_of(state, indexer)?);
    let site = Arc::new(
        open_site(
            state,
            indexer.id,
            &indexer.name,
            &definition_id,
            settings,
            &indexer.url,
        )
        .await?,
    );
    state
        .cardigann
        .open
        .lock()
        .await
        .insert(indexer.id, Arc::clone(&site));
    Ok(site)
}

/// Search target of an indexer.
pub async fn search_target(state: &AppState, indexer: &Indexer) -> CommandResult<SearchTarget> {
    let source = if indexer.kind == KIND_CARDIGANN {
        Source::Cardigann {
            indexer: cardigann_indexer(state, indexer).await?,
            categories: indexer.categories.clone(),
        }
    } else {
        Source::Torznab(torznab_config(state, indexer)?)
    };
    Ok(SearchTarget {
        indexer_id: indexer.id,
        name: indexer.name.clone(),
        source,
    })
}

fn placeholder(field: &str) -> String {
    format!("GD_SECRET_{field}_")
}

fn encoded_placeholder(field: &str) -> String {
    format!("GD_SECRETQ_{field}_")
}

/// Replaces the secret values (passkeys...) found in a link by placeholders, so that the
/// link can be stored.
pub fn redact_secrets(link: &str, secrets: &HashMap<String, String>) -> String {
    let mut link = link.to_owned();
    for (field, value) in secrets {
        if value.trim().len() < 4 {
            continue;
        }
        let encoded = gd_indexers::cardigann::filters::query_escape(value);
        if encoded != *value {
            link = link.replace(&encoded, &encoded_placeholder(field));
        }
        link = link.replace(value.as_str(), &placeholder(field));
    }
    link
}

/// Puts the secret values back into a stored link.
pub fn restore_secrets(link: &str, secrets: &HashMap<String, String>) -> String {
    let mut link = link.to_owned();
    for (field, value) in secrets {
        let encoded = gd_indexers::cardigann::filters::query_escape(value);
        link = link
            .replace(&encoded_placeholder(field), &encoded)
            .replace(&placeholder(field), value);
    }
    link
}

/// Downloads the `.torrent` file (or gets the magnet link) of a stored link.
pub async fn fetch_release(
    state: &AppState,
    indexer: Option<&Indexer>,
    link: &str,
) -> CommandResult<TorrentPayload> {
    match indexer {
        Some(indexer) if indexer.kind == KIND_CARDIGANN => {
            let secrets = secrets_of(state, indexer)?;
            let link = restore_secrets(link, &secrets);
            let site = cardigann_indexer(state, indexer).await?;
            match site.download(&link).await {
                Ok(DownloadResult::Torrent(bytes)) => Ok(TorrentPayload::File {
                    name: "release.torrent".into(),
                    bytes,
                }),
                Ok(DownloadResult::Magnet(magnet)) => Ok(TorrentPayload::Magnet(magnet)),
                Err(error) => Err(gd_indexers::IndexerError::Cardigann(error).into()),
            }
        }
        _ => {
            let api_key = match indexer {
                Some(indexer) => api_key_of(state, indexer)?,
                None => None,
            };
            let url = restore_api_key(link, api_key.as_deref());
            Ok(fetch_torrent(&state.download_http, &url).await?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_kept_out_of_stored_links() {
        let mut secrets = HashMap::new();
        secrets.insert("passkey".to_owned(), "abc123/+x".to_owned());
        secrets.insert("pin".to_owned(), "12".to_owned());
        let link = "https://t.example/dl.php?id=1&passkey=abc123%2F%2Bx&k=abc123/+x";
        let stored = redact_secrets(link, &secrets);
        assert!(!stored.contains("abc123"), "{stored}");
        assert!(stored.contains("GD_SECRETQ_passkey_") && stored.contains("GD_SECRET_passkey_"));
        assert_eq!(restore_secrets(&stored, &secrets), link);
    }
}
