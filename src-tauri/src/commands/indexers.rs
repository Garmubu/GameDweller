//! Indexers tab: sites of the definition catalog, Torznab feeds, tests and pauses.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use gd_core::activity::{self, ActivityKind, NewActivity};
use gd_core::indexers::{self, CatalogInput, Indexer, IndexerInput, IndexerSource, KIND_CARDIGANN};
use gd_core::secrets::names;
use gd_indexers::backoff::Status;
use gd_indexers::catalog::{DefinitionInfo, Listing};
use gd_indexers::links::mask_secret;
use gd_indexers::torznab::{self, TorznabConfig};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{Emitter, State};
use tauri_plugin_opener::OpenerExt;

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::indexing::{self, api_key_of, open_site};
use crate::state::AppState;

const TEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Time allowed to a test of a catalog site (login and two searches).
const SITE_TEST_TIMEOUT: Duration = Duration::from_secs(90);

/// Torznab form: the editable fields plus the API key. `api_key`: `None` keeps the stored
/// key, an empty string removes it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexerForm {
    #[serde(flatten)]
    pub input: IndexerInput,
    #[serde(default)]
    pub api_key: Option<String>,
}

/// Catalog site form. `settings` holds every setting of the definition; the secret ones are
/// moved to the Credential Manager (an empty secret keeps the stored value).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogForm {
    #[serde(flatten)]
    pub input: CatalogInput,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub ok: bool,
    pub message: Option<String>,
    /// Code of the error, for its translation.
    pub code: Option<String>,
    /// Variable part of the error message.
    pub detail: Option<String>,
    pub server_title: Option<String>,
    /// Results of the test search of a catalog site.
    pub results: Option<usize>,
}

impl TestResult {
    fn failure(error: &CommandError) -> Self {
        Self {
            ok: false,
            message: Some(error.message.clone()),
            code: Some(error.code.clone()),
            detail: error.detail.clone(),
            server_title: None,
            results: None,
        }
    }
}

fn indexer_error(error: gd_indexers::IndexerError, secret: Option<&str>) -> CommandError {
    CommandError::new(error.code(), mask_secret(&error.to_string(), secret))
        .with_detail(error.detail().map(|detail| mask_secret(&detail, secret)))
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

/// A catalog site is private when its definition says so; a Torznab feed when the user
/// ticked it.
async fn with_private_flag(state: &AppState, mut indexer: Indexer) -> Indexer {
    if indexer.kind == KIND_CARDIGANN
        && let Some(definition) = &indexer.definition_id
    {
        indexer.private = state.catalog.kind(definition).await == "private";
    }
    indexer
}

#[tauri::command]
pub async fn indexers_list(state: State<'_, AppState>) -> CommandResult<Vec<Indexer>> {
    let mut out = Vec::new();
    for indexer in indexers::list(&state.db).await? {
        out.push(with_private_flag(&state, indexer).await);
    }
    Ok(out)
}

/// Indexers paused after failures in a row, by id.
#[tauri::command]
pub async fn indexers_status(state: State<'_, AppState>) -> CommandResult<HashMap<i64, Status>> {
    Ok(state.backoff.all())
}

/// Ends the pause of an indexer.
#[tauri::command]
pub async fn indexers_resume(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    state.backoff.ok(id);
    Ok(())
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
    let indexer = indexers::update(&state.db, id, &form.input).await?;
    store_api_key(&state, &indexer, form.api_key.as_deref()).await?;
    state.backoff.ok(id);
    journal(
        &state,
        format!("Indexer {} updated", indexer.name),
        json!({ "action": "updated", "name": indexer.name }),
    )
    .await;
    Ok(indexers::get(&state.db, id).await?)
}

/// Splits the settings of a form: non-secret ones stay in the database, secret ones go to the
/// Credential Manager. Returns the non-secret settings and the secrets to store.
async fn split_settings(
    state: &AppState,
    input: &CatalogInput,
) -> CommandResult<(BTreeMap<String, String>, HashMap<String, String>, bool)> {
    let definition = state.catalog.get(input.definition_id.trim()).await?;
    let custom = state
        .catalog
        .info(&definition.id)
        .await
        .map(|info| info.custom)
        .unwrap_or(false);
    let mut plain = BTreeMap::new();
    let mut secrets = HashMap::new();
    for field in &definition.settings {
        if field.is_info() {
            continue;
        }
        let Some(value) = input.settings.get(&field.name) else {
            continue;
        };
        if field.is_secret() {
            secrets.insert(field.name.clone(), value.clone());
        } else {
            plain.insert(field.name.clone(), value.clone());
        }
    }
    Ok((plain, secrets, custom))
}

/// Stores the secrets of a site; an empty value keeps the stored one. Returns the names of
/// the secrets now stored.
fn store_secrets(
    state: &AppState,
    id: i64,
    secrets: &HashMap<String, String>,
    previous: &[String],
) -> CommandResult<Vec<String>> {
    let mut stored: Vec<String> = previous.to_vec();
    for (field, value) in secrets {
        if value.trim().is_empty() {
            continue;
        }
        state
            .secrets
            .set(&names::indexer_setting(id, field), value.trim())?;
        if !stored.contains(field) {
            stored.push(field.clone());
        }
    }
    stored.sort();
    Ok(stored)
}

#[tauri::command]
pub async fn indexers_add_catalog(
    state: State<'_, AppState>,
    form: CatalogForm,
) -> CommandResult<Indexer> {
    let (plain, secrets, custom) = split_settings(&state, &form.input).await?;
    let mut input = form.input.clone();
    input.settings = plain;
    let source = if custom {
        IndexerSource::Custom
    } else {
        IndexerSource::Catalog
    };
    let indexer = indexers::insert_catalog(&state.db, &input, source, &[]).await?;
    let stored = store_secrets(&state, indexer.id, &secrets, &[])?;
    let indexer = indexers::update_catalog(&state.db, indexer.id, &input, &stored).await?;
    journal(
        &state,
        format!("Indexer {} added", indexer.name),
        json!({ "action": "added", "name": indexer.name, "definition": input.definition_id }),
    )
    .await;
    let _ = state.app.emit(events::INDEXERS_CHANGED, indexer.id);
    Ok(with_private_flag(&state, indexer).await)
}

#[tauri::command]
pub async fn indexers_update_catalog(
    state: State<'_, AppState>,
    id: i64,
    form: CatalogForm,
) -> CommandResult<Indexer> {
    let existing = indexers::get(&state.db, id).await?;
    let (plain, secrets, _) = split_settings(&state, &form.input).await?;
    let mut input = form.input.clone();
    input.settings = plain;
    input.definition_id = existing.definition_id.clone().unwrap_or_default();
    let stored = store_secrets(&state, id, &secrets, &existing.secret_fields)?;
    let indexer = indexers::update_catalog(&state.db, id, &input, &stored).await?;
    state.cardigann.forget(id).await;
    state.backoff.ok(id);
    journal(
        &state,
        format!("Indexer {} updated", indexer.name),
        json!({ "action": "updated", "name": indexer.name }),
    )
    .await;
    let _ = state.app.emit(events::INDEXERS_CHANGED, id);
    Ok(with_private_flag(&state, indexer).await)
}

#[tauri::command]
pub async fn indexers_set_enabled(
    state: State<'_, AppState>,
    id: i64,
    enabled: bool,
) -> CommandResult<Indexer> {
    indexers::set_enabled(&state.db, id, enabled).await?;
    let indexer = indexers::get(&state.db, id).await?;
    Ok(with_private_flag(&state, indexer).await)
}

#[tauri::command]
pub async fn indexers_delete(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    let indexer = indexers::get(&state.db, id).await?;
    indexers::delete(&state.db, id).await?;
    if indexer.api_key_ref.is_some() {
        state.secrets.delete(&names::indexer_api_key(id))?;
    }
    for field in &indexer.secret_fields {
        state.secrets.delete(&names::indexer_setting(id, field))?;
    }
    state.cardigann.forget(id).await;
    state.backoff.ok(id);
    journal(
        &state,
        format!("Indexer {} deleted", indexer.name),
        json!({ "action": "deleted", "name": indexer.name }),
    )
    .await;
    let _ = state.app.emit(events::INDEXERS_CHANGED, id);
    Ok(())
}

async fn run_torznab_test(state: &AppState, config: TorznabConfig) -> TestResult {
    match torznab::caps(&state.http, &config, TEST_TIMEOUT).await {
        Ok(caps) if caps.search_available => TestResult {
            ok: true,
            message: None,
            code: None,
            detail: None,
            server_title: caps.server_title,
            results: None,
        },
        Ok(caps) => TestResult {
            ok: false,
            message: Some("The indexer does not support searching.".into()),
            code: Some("indexer.no_search".into()),
            detail: None,
            server_title: caps.server_title,
            results: None,
        },
        Err(error) => TestResult::failure(&indexer_error(error, config.api_key.as_deref())),
    }
}

async fn run_site_test(site: &gd_indexers::cardigann::CardigannIndexer) -> TestResult {
    match tokio::time::timeout(SITE_TEST_TIMEOUT, site.test()).await {
        Ok(Ok(results)) => TestResult {
            ok: true,
            message: None,
            code: None,
            detail: None,
            server_title: None,
            results: Some(results),
        },
        Ok(Err(error)) => TestResult::failure(&gd_indexers::IndexerError::Cardigann(error).into()),
        Err(_) => TestResult::failure(&gd_indexers::IndexerError::Timeout.into()),
    }
}

/// Tests a saved indexer. A success ends its pause.
#[tauri::command]
pub async fn indexers_test(state: State<'_, AppState>, id: i64) -> CommandResult<TestResult> {
    let indexer = indexers::get(&state.db, id).await?;
    let result = if indexer.kind == KIND_CARDIGANN {
        state.cardigann.forget(id).await;
        match indexing::cardigann_indexer(&state, &indexer).await {
            Ok(site) => run_site_test(&site).await,
            Err(error) => TestResult::failure(&error),
        }
    } else {
        let config = indexing::torznab_config(&state, &indexer)?;
        run_torznab_test(&state, config).await
    };
    if result.ok {
        state.backoff.ok(id);
    }
    Ok(result)
}

/// Tests Torznab settings before saving them. Without `api_key`, the key stored for `id` is
/// used.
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
    Ok(run_torznab_test(&state, config).await)
}

/// Tests the settings of a catalog site before saving them. Empty secrets use the values
/// stored for `id`.
#[tauri::command]
pub async fn indexers_test_catalog_form(
    state: State<'_, AppState>,
    id: Option<i64>,
    form: CatalogForm,
) -> CommandResult<TestResult> {
    let input = match form.input.normalized() {
        Ok(input) => input,
        Err(error) => return Ok(TestResult::failure(&error.into())),
    };
    let mut settings: HashMap<String, String> = input
        .settings
        .iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if let Some(id) = id {
        let existing = indexers::get(&state.db, id).await?;
        for (field, value) in indexing::secrets_of(&state, &existing)? {
            settings.entry(field).or_insert(value);
        }
    }
    let site = match open_site(
        &state,
        id.unwrap_or(0),
        &input.name,
        &input.definition_id,
        settings,
        &input.url,
    )
    .await
    {
        Ok(site) => site,
        Err(error) => return Ok(TestResult::failure(&error)),
    };
    let result = run_site_test(&site).await;
    if result.ok
        && let Some(id) = id
    {
        state.backoff.ok(id);
    }
    Ok(result)
}

/// The catalog of definitions. The categories of the sites (games or not) are read in the
/// background the first time; `definitions-indexed` is emitted when done.
#[tauri::command]
pub async fn indexer_definitions_list(state: State<'_, AppState>) -> CommandResult<Listing> {
    let listing = state.catalog.list().await?;
    if listing.games_indexed < listing.definitions.len() && !state.catalog.indexing().await {
        let catalog = state.catalog.clone();
        let app = state.app.clone();
        tauri::async_runtime::spawn(async move {
            catalog.build_games_index().await;
            let _ = app.emit(events::DEFINITIONS_INDEXED, ());
        });
    }
    Ok(listing)
}

/// Downloads the list of definitions again.
#[tauri::command]
pub async fn indexer_definitions_refresh(state: State<'_, AppState>) -> CommandResult<Listing> {
    state.catalog.refresh().await;
    indexer_definitions_list(state).await
}

/// Settings form of a definition.
#[tauri::command]
pub async fn indexer_definition_get(
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<DefinitionInfo> {
    Ok(state.catalog.info(&id).await?)
}

/// Opens the folder of the user's own definitions in the Explorer.
#[tauri::command]
pub async fn indexers_open_custom_dir(state: State<'_, AppState>) -> CommandResult<()> {
    let dir = state.catalog.custom_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| CommandError::new("app.open_failed", e.to_string()))?;
    state
        .app
        .opener()
        .open_path(dir.display().to_string(), None::<&str>)
        .map_err(|e| CommandError::new("app.open_failed", e.to_string()))
}
