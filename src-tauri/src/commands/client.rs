use gd_clients::{ClientInfo, TorrentClient};
use gd_core::download_clients::{self, ClientCredentials};
use gd_core::secrets::names;
use serde::Serialize;
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;
use crate::torrent::{build_client, stored_credentials};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientSettings {
    pub url: Option<String>,
    pub username: Option<String>,
    pub has_password: bool,
    pub category: String,
}

async fn current_settings(state: &AppState) -> CommandResult<ClientSettings> {
    let Some(client) = download_clients::get_default(&state.db).await? else {
        return Ok(ClientSettings {
            url: None,
            username: None,
            has_password: false,
            category: download_clients::DEFAULT_CATEGORY.into(),
        });
    };
    let credentials = stored_credentials(state, &client)?;
    Ok(ClientSettings {
        url: Some(client.url),
        username: credentials
            .as_ref()
            .map(|c| c.username.clone())
            .filter(|u| !u.is_empty()),
        has_password: credentials.is_some_and(|c| !c.password.is_empty()),
        category: client.category,
    })
}

/// Credentials to use: the typed ones, or the stored password when none was typed.
async fn resolve_credentials(
    state: &AppState,
    username: Option<String>,
    password: Option<String>,
) -> CommandResult<ClientCredentials> {
    let username = username.unwrap_or_default().trim().to_owned();
    let password = match password {
        Some(password) => password,
        None => match download_clients::get_default(&state.db).await? {
            Some(client) => stored_credentials(state, &client)?
                .map(|c| c.password)
                .unwrap_or_default(),
            None => String::new(),
        },
    };
    Ok(ClientCredentials { username, password })
}

#[tauri::command]
pub async fn client_get(state: State<'_, AppState>) -> CommandResult<ClientSettings> {
    current_settings(&state).await
}

/// Tests a qBittorrent Web UI. Without `password`, the stored password is used.
#[tauri::command]
pub async fn client_test(
    state: State<'_, AppState>,
    url: String,
    username: Option<String>,
    password: Option<String>,
) -> CommandResult<ClientInfo> {
    let credentials = resolve_credentials(&state, username, password).await?;
    let client = build_client(&url, Some(&credentials))?;
    Ok(client.test().await?)
}

/// Saves the client settings; the credentials go to the Windows Credential Manager.
#[tauri::command]
pub async fn client_save(
    state: State<'_, AppState>,
    url: String,
    username: Option<String>,
    password: Option<String>,
) -> CommandResult<ClientSettings> {
    let credentials = resolve_credentials(&state, username, password).await?;
    let client = download_clients::save_default(&state.db, &url).await?;
    let reference = names::download_client_credentials(client.id);
    if credentials.username.is_empty() && credentials.password.is_empty() {
        state.secrets.delete(&reference)?;
        download_clients::set_credentials_ref(&state.db, client.id, None).await?;
    } else {
        let json = serde_json::to_string(&credentials)
            .map_err(|e| crate::error::CommandError::internal(e.to_string()))?;
        state.secrets.set(&reference, &json)?;
        download_clients::set_credentials_ref(&state.db, client.id, Some(&reference)).await?;
    }
    state.clients.reset().await;
    current_settings(&state).await
}
