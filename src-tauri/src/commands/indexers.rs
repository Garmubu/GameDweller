use std::time::Duration;

use gd_core::activity::{self, ActivityKind, NewActivity};
use gd_core::indexers::{self, Indexer, IndexerInput, IndexerSource};
use gd_core::secrets::names;
use gd_core::settings;
use gd_indexers::links::mask_secret;
use gd_indexers::prowlarr;
use gd_indexers::torznab::{self, TorznabConfig};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

const TEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Indexer form: the editable fields plus the API key. `api_key`: `None` keeps the stored
/// key, an empty string removes it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexerForm {
    #[serde(flatten)]
    pub input: IndexerInput,
    #[serde(default)]
    pub api_key: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub ok: bool,
    pub message: Option<String>,
    pub server_title: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProwlarrStatus {
    pub url: Option<String>,
    pub has_api_key: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub version: String,
}

fn indexer_error(error: gd_indexers::IndexerError, secret: Option<&str>) -> CommandError {
    CommandError::new(error.code(), mask_secret(&error.to_string(), secret))
}

/// API key of an indexer, read from the Windows Credential Manager.
pub fn api_key_of(state: &AppState, indexer: &Indexer) -> CommandResult<Option<String>> {
    match &indexer.api_key_ref {
        Some(reference) => Ok(state.secrets.get(reference)?),
        None => Ok(None),
    }
}

/// Torznab settings of an indexer.
pub fn torznab_config(state: &AppState, indexer: &Indexer) -> CommandResult<TorznabConfig> {
    Ok(TorznabConfig {
        url: indexer.url.clone(),
        api_key: api_key_of(state, indexer)?,
        categories: indexer.categories.clone(),
    })
}

async fn store_api_key(
    state: &AppState,
    indexer: &Indexer,
    api_key: Option<&str>,
) -> CommandResult<()> {
    let Some(api_key) = api_key else {
        return Ok(());
    };
    let reference = names::indexer_api_key(indexer.id);
    if api_key.trim().is_empty() {
        state.secrets.delete(&reference)?;
        indexers::set_api_key_ref(&state.db, indexer.id, None).await?;
    } else {
        state.secrets.set(&reference, api_key.trim())?;
        indexers::set_api_key_ref(&state.db, indexer.id, Some(&reference)).await?;
    }
    Ok(())
}

async fn journal(state: &AppState, message: String, data: serde_json::Value) {
    activity::record_quietly(
        &state.db,
        NewActivity::new(ActivityKind::IndexerChanged, message).data(data),
    )
    .await;
}

#[tauri::command]
pub async fn indexers_list(state: State<'_, AppState>) -> CommandResult<Vec<Indexer>> {
    Ok(indexers::list(&state.db).await?)
}

#[tauri::command]
pub async fn indexers_add(state: State<'_, AppState>, form: IndexerForm) -> CommandResult<Indexer> {
    let indexer = indexers::insert(&state.db, &form.input, IndexerSource::Manual, None).await?;
    store_api_key(&state, &indexer, form.api_key.as_deref()).await?;
    journal(
        &state,
        format!("Indexer {} added", indexer.name),
        json!({ "action": "added", "name": indexer.name }),
    )
    .await;
    Ok(indexers::get(&state.db, indexer.id).await?)
}

#[tauri::command]
pub async fn indexers_update(
    state: State<'_, AppState>,
    id: i64,
    form: IndexerForm,
) -> CommandResult<Indexer> {
    let existing = indexers::get(&state.db, id).await?;
    let mut input = form.input;
    if existing.source == IndexerSource::Prowlarr {
        // The address of an imported indexer is managed by the Prowlarr synchronisation.
        input.url = existing.url.clone();
    }
    let indexer = indexers::update(&state.db, id, &input).await?;
    if existing.source == IndexerSource::Manual {
        store_api_key(&state, &indexer, form.api_key.as_deref()).await?;
    }
    journal(
        &state,
        format!("Indexer {} updated", indexer.name),
        json!({ "action": "updated", "name": indexer.name }),
    )
    .await;
    Ok(indexers::get(&state.db, id).await?)
}

#[tauri::command]
pub async fn indexers_set_enabled(
    state: State<'_, AppState>,
    id: i64,
    enabled: bool,
) -> CommandResult<Indexer> {
    indexers::set_enabled(&state.db, id, enabled).await?;
    Ok(indexers::get(&state.db, id).await?)
}

#[tauri::command]
pub async fn indexers_delete(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    let indexer = indexers::get(&state.db, id).await?;
    indexers::delete(&state.db, id).await?;
    if indexer.source == IndexerSource::Manual {
        state.secrets.delete(&names::indexer_api_key(id))?;
    }
    journal(
        &state,
        format!("Indexer {} deleted", indexer.name),
        json!({ "action": "deleted", "name": indexer.name }),
    )
    .await;
    Ok(())
}

async fn run_test(state: &AppState, config: TorznabConfig) -> TestResult {
    match torznab::caps(&state.http, &config, TEST_TIMEOUT).await {
        Ok(caps) if caps.search_available => TestResult {
            ok: true,
            message: None,
            server_title: caps.server_title,
        },
        Ok(caps) => TestResult {
            ok: false,
            message: Some("The indexer does not support searching.".into()),
            server_title: caps.server_title,
        },
        Err(error) => TestResult {
            ok: false,
            message: Some(indexer_error(error, config.api_key.as_deref()).message),
            server_title: None,
        },
    }
}

/// Tests a saved indexer.
#[tauri::command]
pub async fn indexers_test(state: State<'_, AppState>, id: i64) -> CommandResult<TestResult> {
    let indexer = indexers::get(&state.db, id).await?;
    let config = torznab_config(&state, &indexer)?;
    Ok(run_test(&state, config).await)
}

/// Tests settings before saving them. Without `api_key`, the key stored for `id` is used.
#[tauri::command]
pub async fn indexers_test_form(
    state: State<'_, AppState>,
    id: Option<i64>,
    url: String,
    api_key: Option<String>,
) -> CommandResult<TestResult> {
    let api_key = match (api_key.filter(|key| !key.trim().is_empty()), id) {
        (Some(key), _) => Some(key.trim().to_owned()),
        (None, Some(id)) => {
            let indexer = indexers::get(&state.db, id).await?;
            api_key_of(&state, &indexer)?
        }
        (None, None) => None,
    };
    let config = TorznabConfig {
        url,
        api_key,
        categories: vec![indexers::DEFAULT_CATEGORY],
    };
    Ok(run_test(&state, config).await)
}

#[tauri::command]
pub async fn prowlarr_status(state: State<'_, AppState>) -> CommandResult<ProwlarrStatus> {
    Ok(ProwlarrStatus {
        url: state.settings.read().await.prowlarr_url.clone(),
        has_api_key: state.secrets.get(names::PROWLARR_API_KEY)?.is_some(),
    })
}

fn prowlarr_key(state: &AppState, api_key: Option<String>) -> CommandResult<String> {
    match api_key.filter(|key| !key.trim().is_empty()) {
        Some(key) => Ok(key.trim().to_owned()),
        None => state.secrets.get(names::PROWLARR_API_KEY)?.ok_or_else(|| {
            CommandError::new("prowlarr.missing_key", "The Prowlarr API key is required.")
        }),
    }
}

/// Tests the connection to Prowlarr. Returns its version.
#[tauri::command]
pub async fn prowlarr_test(
    state: State<'_, AppState>,
    url: String,
    api_key: Option<String>,
) -> CommandResult<String> {
    let key = prowlarr_key(&state, api_key)?;
    prowlarr::status(&state.http, &url, &key)
        .await
        .map_err(|e| indexer_error(e, Some(&key)))
}

/// Imports the torrent indexers of Prowlarr: new ones are added, existing ones updated and
/// those removed from Prowlarr deleted. The URL and key are remembered.
#[tauri::command]
pub async fn prowlarr_sync(
    state: State<'_, AppState>,
    url: String,
    api_key: Option<String>,
) -> CommandResult<SyncReport> {
    let url = url.trim().trim_end_matches('/').to_owned();
    let key = prowlarr_key(&state, api_key)?;
    let version = prowlarr::status(&state.http, &url, &key)
        .await
        .map_err(|e| indexer_error(e, Some(&key)))?;
    let remote = prowlarr::torrent_indexers(&state.http, &url, &key)
        .await
        .map_err(|e| indexer_error(e, Some(&key)))?;

    state.secrets.set(names::PROWLARR_API_KEY, &key)?;
    {
        let mut current = state.settings.write().await;
        let mut updated = current.clone();
        updated.prowlarr_url = Some(url.clone());
        settings::save(&state.db, &updated).await?;
        *current = updated;
    }

    let mut report = SyncReport {
        added: 0,
        updated: 0,
        removed: 0,
        version,
    };
    let mut seen = Vec::with_capacity(remote.len());
    for item in &remote {
        seen.push(item.id);
        let torznab_url =
            prowlarr::torznab_url(&url, item.id).map_err(|e| indexer_error(e, Some(&key)))?;
        let priority = item.priority.unwrap_or(25).clamp(1, 50);
        match indexers::find_by_external_id(&state.db, IndexerSource::Prowlarr, item.id).await? {
            Some(existing) => {
                let input = IndexerInput {
                    name: item.name.clone(),
                    url: torznab_url,
                    categories: existing.categories.clone(),
                    priority,
                    enabled: existing.enabled,
                    trusted: existing.trusted,
                };
                indexers::update(&state.db, existing.id, &input).await?;
                indexers::set_api_key_ref(&state.db, existing.id, Some(names::PROWLARR_API_KEY))
                    .await?;
                report.updated += 1;
            }
            None => {
                let input = IndexerInput {
                    name: item.name.clone(),
                    url: torznab_url,
                    categories: vec![indexers::DEFAULT_CATEGORY],
                    priority,
                    enabled: true,
                    trusted: false,
                };
                let created =
                    indexers::insert(&state.db, &input, IndexerSource::Prowlarr, Some(item.id))
                        .await?;
                indexers::set_api_key_ref(&state.db, created.id, Some(names::PROWLARR_API_KEY))
                    .await?;
                report.added += 1;
            }
        }
    }
    for indexer in indexers::list(&state.db).await? {
        if indexer.source == IndexerSource::Prowlarr
            && indexer.external_id.is_some_and(|id| !seen.contains(&id))
        {
            indexers::delete(&state.db, indexer.id).await?;
            report.removed += 1;
        }
    }
    journal(
        &state,
        format!(
            "Prowlarr synchronised: {} added, {} updated, {} removed",
            report.added, report.updated, report.removed
        ),
        json!({
            "action": "prowlarr_sync",
            "added": report.added,
            "updated": report.updated,
            "removed": report.removed,
        }),
    )
    .await;
    Ok(report)
}
