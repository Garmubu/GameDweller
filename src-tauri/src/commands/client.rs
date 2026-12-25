use std::path::Path;

use gd_clients::{ClientDescription, ClientInfo};
use gd_core::builtin_torrents;
use gd_core::download_clients::{
    self, BuiltinSettings, ClientCredentials, ClientInput, DownloadClient,
};
use gd_core::downloads;
use gd_core::folders::check_download_folder;
use gd_core::secrets::names;
use gd_torrent::{check_proxy, check_settings};
use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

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
    /// Settings of the integrated client.
    pub builtin: BuiltinSettings,
    /// Downloads in progress that stay with another client than the chosen one.
    pub elsewhere: usize,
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
    #[serde(default)]
    pub builtin: BuiltinSettings,
}

/// The downloads in progress given to another client than the chosen one.
async fn elsewhere(state: &AppState) -> CommandResult<usize> {
    let Some(chosen) = download_clients::get_default(&state.db).await? else {
        return Ok(0);
    };
    Ok(downloads::list_active(&state.db)
        .await?
        .iter()
        .filter(|download| download.client_id.is_some_and(|id| id != chosen.id))
        .count())
}

/// The saved settings of a kind of client, or of the chosen one.
async fn current_settings(state: &AppState, kind: Option<&str>) -> CommandResult<ClientSettings> {
    let saved: Option<DownloadClient> = match kind {
        Some(kind) => download_clients::find_kind(&state.db, kind).await?,
        None => download_clients::get_default(&state.db).await?,
    };
    let Some(client) = saved else {
        let kind = kind.unwrap_or("qbittorrent");
        return Ok(ClientSettings {
            configured: false,
            kind: kind.to_owned(),
            url: None,
            username: None,
            has_password: false,
            category: download_clients::DEFAULT_CATEGORY.into(),
            // The integrated client needs a folder: one is proposed.
            save_path: (kind == download_clients::BUILTIN)
                .then(|| state.app.path().download_dir().ok())
                .flatten()
                .map(|downloads| downloads.join("GameDweller").display().to_string()),
            builtin: BuiltinSettings::default(),
            elsewhere: 0,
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
        builtin: client.builtin,
        elsewhere: elsewhere(state).await?,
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
        None => match download_clients::find_kind(&state.db, &form.kind).await? {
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
pub async fn client_get(
    state: State<'_, AppState>,
    kind: Option<String>,
) -> CommandResult<ClientSettings> {
    current_settings(&state, kind.as_deref()).await
}

/// Tests a client with the typed settings.
#[tauri::command]
pub async fn client_test(
    state: State<'_, AppState>,
    form: ClientForm,
) -> CommandResult<ClientInfo> {
    if form.kind == download_clients::BUILTIN {
        return test_builtin(&state, &form).await;
    }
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

/// Checks what the integrated client needs: its folder, its port and its proxy.
async fn test_builtin(state: &AppState, form: &ClientForm) -> CommandResult<ClientInfo> {
    let settings = &form.builtin;
    // the port the client already listens on is its own
    let listens = state
        .clients
        .running_builtin()
        .await
        .is_some_and(|client| client.config().engine.port == settings.listen_port);
    let port = (!listens && settings.proxy.is_none()).then_some(settings.listen_port);
    check_builtin(form, port).await?;
    Ok(ClientInfo {
        name: "GameDweller".into(),
        version: state.app.package_info().version.to_string(),
        api_version: String::new(),
        warnings: Vec::new(),
    })
}

async fn check_builtin(form: &ClientForm, port: Option<u16>) -> CommandResult<()> {
    let folder = form
        .save_path
        .as_deref()
        .map(str::trim)
        .filter(|f| !f.is_empty());
    check_settings(folder.map(Path::new), port).map_err(gd_clients::ClientError::from)?;
    if let Some(proxy) = &form.builtin.proxy {
        check_proxy(proxy)
            .await
            .map_err(gd_clients::ClientError::from)?;
    }
    Ok(())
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
    let mut form = form;
    form.builtin.proxy = form
        .builtin
        .proxy
        .map(|proxy| proxy.trim().to_owned())
        .filter(|proxy| !proxy.is_empty());
    let credentials = resolve_credentials(&state, &form).await?;
    // Checked before saving: an unknown kind or address is refused with its own message.
    if form.kind == download_clients::BUILTIN {
        check_builtin(&form, None).await?;
    } else {
        client_config(
            &form.kind,
            &form.url,
            None,
            &form.category,
            form.save_path.as_deref(),
        )?;
    }
    let client = download_clients::save_default(
        &state.db,
        &ClientInput {
            kind: form.kind.clone(),
            url: form.url.clone(),
            username: Some(credentials.username.clone()),
            category: form.category.clone(),
            save_path: form.save_path.clone(),
            builtin: form.builtin.clone(),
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
    // Started at once, so that a port already taken is reported here.
    if client.kind == download_clients::BUILTIN {
        state.builtin().await?;
    } else if !builtin_torrents::list(&state.db).await?.is_empty()
        && let Err(error) = state.builtin().await
    {
        // its earlier torrents keep being shared, without blocking the new client
        tracing::warn!(code = %error.code, "the integrated client did not start again");
    }
    current_settings(&state, None).await
}
