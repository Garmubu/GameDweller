//! Access to the configured torrent client.

use std::sync::Arc;

use gd_clients::{QBittorrent, QBittorrentConfig};
use gd_core::download_clients::{self, ClientCredentials, DownloadClient};
use tokio::sync::Mutex;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Keeps one connected client so that the qBittorrent session is reused.
#[derive(Default)]
pub struct ClientCache {
    current: Mutex<Option<(String, Arc<QBittorrent>)>>,
}

impl ClientCache {
    /// Forgets the connection (after the settings changed).
    pub async fn reset(&self) {
        *self.current.lock().await = None;
    }
}

/// Reads the credentials of a client from the Windows Credential Manager.
pub fn stored_credentials(
    state: &AppState,
    client: &DownloadClient,
) -> CommandResult<Option<ClientCredentials>> {
    let Some(reference) = &client.credentials_ref else {
        return Ok(None);
    };
    match state.secrets.get(reference)? {
        Some(json) => Ok(serde_json::from_str(&json).ok()),
        None => Ok(None),
    }
}

pub fn build_client(
    url: &str,
    credentials: Option<&ClientCredentials>,
) -> CommandResult<QBittorrent> {
    Ok(QBittorrent::new(QBittorrentConfig {
        url: url.to_owned(),
        username: credentials
            .map(|c| c.username.clone())
            .filter(|u| !u.is_empty()),
        password: credentials.map(|c| c.password.clone()),
    })?)
}

impl AppState {
    /// The configured client, connected lazily.
    pub async fn torrent_client(&self) -> CommandResult<(DownloadClient, Arc<QBittorrent>)> {
        let config = download_clients::get_default(&self.db)
            .await?
            .filter(|client| client.enabled)
            .ok_or_else(|| {
                CommandError::new(
                    "client.not_configured",
                    "No torrent client is configured (Settings → Torrent client).",
                )
            })?;
        let credentials = stored_credentials(self, &config)?;
        let key = format!(
            "{}|{}",
            config.url,
            credentials
                .as_ref()
                .map(|c| c.username.as_str())
                .unwrap_or_default()
        );
        let mut current = self.clients.current.lock().await;
        if let Some((cached_key, client)) = current.as_ref()
            && *cached_key == key
        {
            return Ok((config, client.clone()));
        }
        let client = Arc::new(build_client(&config.url, credentials.as_ref())?);
        *current = Some((key, client.clone()));
        Ok((config, client))
    }
}
