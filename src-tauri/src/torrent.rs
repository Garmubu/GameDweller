//! Access to the configured torrent client.

use std::sync::Arc;

use gd_clients::{ClientConfig, ClientKind, TorrentClient};
use gd_core::download_clients::{self, ClientCredentials, DownloadClient};
use tokio::sync::Mutex;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Keeps one connected client so that its session (cookie, token, session id) is reused.
#[derive(Default)]
pub struct ClientCache {
    current: Mutex<Option<(String, Arc<dyn TorrentClient>)>>,
}

impl ClientCache {
    /// Forgets the connection (after the settings changed).
    pub async fn reset(&self) {
        *self.current.lock().await = None;
    }
}

/// Reads the credentials of a client: the password from the Windows Credential Manager, the
/// user name from the database (clients configured by 0.1 keep it in the Credential Manager).
pub fn stored_credentials(
    state: &AppState,
    client: &DownloadClient,
) -> CommandResult<Option<ClientCredentials>> {
    let stored: Option<ClientCredentials> = match &client.credentials_ref {
        Some(reference) => state
            .secrets
            .get(reference)?
            .and_then(|json| serde_json::from_str(&json).ok()),
        None => None,
    };
    let username = client
        .username
        .clone()
        .or_else(|| stored.as_ref().map(|c| c.username.clone()))
        .unwrap_or_default();
    let password = stored.map(|c| c.password).unwrap_or_default();
    if username.is_empty() && password.is_empty() {
        return Ok(None);
    }
    Ok(Some(ClientCredentials { username, password }))
}

/// Connection settings of a client.
pub fn client_config(
    kind: &str,
    url: &str,
    credentials: Option<&ClientCredentials>,
    category: &str,
    save_path: Option<&str>,
) -> CommandResult<ClientConfig> {
    let kind = ClientKind::parse(kind).ok_or_else(|| {
        CommandError::new("client.invalid", format!("unknown torrent client {kind:?}"))
            .with_detail(Some(kind.to_owned()))
    })?;
    Ok(ClientConfig {
        kind,
        url: url.trim().to_owned(),
        username: credentials
            .map(|c| c.username.clone())
            .filter(|u| !u.is_empty()),
        password: credentials
            .map(|c| c.password.clone())
            .filter(|p| !p.is_empty()),
        category: match category.trim() {
            "" => download_clients::DEFAULT_CATEGORY.to_owned(),
            category => category.to_owned(),
        },
        save_path: save_path
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(str::to_owned),
    })
}

pub fn build_client(config: ClientConfig) -> CommandResult<Arc<dyn TorrentClient>> {
    Ok(gd_clients::connect(config)?)
}

impl AppState {
    /// The configured client, connected lazily.
    pub async fn torrent_client(&self) -> CommandResult<(DownloadClient, Arc<dyn TorrentClient>)> {
        let client = download_clients::get_default(&self.db)
            .await?
            .filter(|client| client.enabled)
            .ok_or_else(|| {
                CommandError::new(
                    "client.not_configured",
                    "No torrent client is configured (Settings → Torrent client).",
                )
            })?;
        let credentials = stored_credentials(self, &client)?;
        let config = client_config(
            &client.kind,
            &client.url,
            credentials.as_ref(),
            &client.category,
            client.save_path.as_deref(),
        )?;
        let key = format!(
            "{}|{}|{}|{}|{}",
            client.kind,
            config.url,
            config.username.as_deref().unwrap_or_default(),
            config.category,
            config.save_path.as_deref().unwrap_or_default()
        );
        let mut current = self.clients.current.lock().await;
        if let Some((cached_key, cached)) = current.as_ref()
            && *cached_key == key
        {
            return Ok((client, cached.clone()));
        }
        let connector = build_client(config)?;
        *current = Some((key, connector.clone()));
        Ok((client, connector))
    }
}
