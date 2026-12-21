use gd_clients::{ClientDescription, ClientInfo};
use gd_core::download_clients::{self, ClientCredentials, ClientInput};
use gd_core::folders::check_download_folder;
use gd_core::secrets::names;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;
use crate::torrent::{build_client, client_config, stored_credentials};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientSettings {
    /// A client was saved.
    pub configured: bool,
    pub kind: String,
    pub url: Option<String>,
    pub username: Option<String>,
    pub has_password: bool,
    pub category: String,
    pub save_path: Option<String>,
}

/// Form of the client settings. Without `password`, the stored password is used.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientForm {
    pub kind: String,
    pub url: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub save_path: Option<String>,
}

async fn current_settings(state: &AppState) -> CommandResult<ClientSettings> {
    let Some(client) = download_clients::get_default(&state.db).await? else {
        return Ok(ClientSettings {
            configured: false,
            kind: "qbittorrent".into(),
            url: None,
            username: None,
            has_password: false,
            category: download_clients::DEFAULT_CATEGORY.into(),
            save_path: None,
        });
    };
    let credentials = stored_credentials(state, &client)?;
    Ok(ClientSettings {
        configured: true,
        kind: client.kind,
        url: Some(client.url),
        username: credentials
            .as_ref()
            .map(|c| c.username.clone())
            .filter(|u| !u.is_empty()),
        has_password: credentials.is_some_and(|c| !c.password.is_empty()),
        category: client.category,
        save_path: client.save_path,
    })
}

/// Credentials to use: the typed ones, or the stored password when none was typed.
async fn resolve_credentials(
    state: &AppState,
    form: &ClientForm,
) -> CommandResult<ClientCredentials> {
    let username = form.username.clone().unwrap_or_default().trim().to_owned();
    let password = match &form.password {
        Some(password) => password.clone(),
        None => match download_clients::get_default(&state.db).await? {
            Some(client) => stored_credentials(state, &client)?
                .map(|c| c.password)
                .unwrap_or_default(),
            None => String::new(),
        },
    };
    Ok(ClientCredentials { username, password })
}

/// The supported clients, for the interface.
#[tauri::command]
pub fn client_kinds() -> Vec<ClientDescription> {
    gd_clients::clients()
}

#[tauri::command]
pub async fn client_get(state: State<'_, AppState>) -> CommandResult<ClientSettings> {
    current_settings(&state).await
}

/// Tests a client with the typed settings.
#[tauri::command]
pub async fn client_test(
    state: State<'_, AppState>,
    form: ClientForm,
) -> CommandResult<ClientInfo> {
    let credentials = resolve_credentials(&state, &form).await?;
    let config = client_config(
        &form.kind,
        &form.url,
        Some(&credentials),
        &form.category,
        form.save_path.as_deref(),
    )?;
    Ok(build_client(config)?.test().await?)
}

/// Saves the client settings; the password goes to the Windows Credential Manager.
#[tauri::command]
pub async fn client_save(
    state: State<'_, AppState>,
    form: ClientForm,
) -> CommandResult<ClientSettings> {
    if let Some(folder) = &form.save_path {
        check_download_folder(folder)?;
    }
    let credentials = resolve_credentials(&state, &form).await?;
    // Checked before saving: an unknown kind or address is refused with its own message.
    client_config(
        &form.kind,
        &form.url,
        None,
        &form.category,
        form.save_path.as_deref(),
    )?;
    let client = download_clients::save_default(
        &state.db,
        &ClientInput {
            kind: form.kind.clone(),
            url: form.url.clone(),
            username: Some(credentials.username.clone()),
            category: form.category.clone(),
            save_path: form.save_path.clone(),
        },
    )
    .await?;
    let reference = names::download_client_credentials(client.id);
    if credentials.username.is_empty() && credentials.password.is_empty() {
        state.secrets.delete(&reference)?;
        download_clients::set_credentials_ref(&state.db, client.id, None).await?;
    } else {
        let json = serde_json::to_string(&credentials)
            .map_err(|e| CommandError::internal(e.to_string()))?;
        state.secrets.set(&reference, &json)?;
        download_clients::set_credentials_ref(&state.db, client.id, Some(&reference)).await?;
    }
    state.clients.reset().await;
    current_settings(&state).await
}
