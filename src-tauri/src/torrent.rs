//! Access to the torrent clients: the chosen one, and those that hold earlier downloads.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gd_clients::{ClientConfig, ClientKind, TorrentClient};
use gd_core::builtin_torrents;
use gd_core::download_clients::{self, ClientCredentials, DownloadClient};
use gd_core::downloads::Download;
use gd_torrent::{Builtin, BuiltinConfig, EngineConfig, proxy_url};
use tauri::{AppHandle, Manager};
use tokio::sync::Mutex;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Time between two looks at the queue of the integrated client.
const TICK: Duration = Duration::from_secs(1);
/// Time left to the integrated client to close when GameDweller exits.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// Folder of the integrated client in the application data.
const BUILTIN_DATA: &str = "bittorrent";

type Cached = (String, Arc<dyn TorrentClient>);

/// Keeps the connected clients so that their sessions (cookie, token, session id) are
/// reused, and the integrated client, which runs as long as GameDweller.
#[derive(Default)]
pub struct ClientCache {
    remote: Mutex<HashMap<i64, Cached>>,
    builtin: Mutex<Option<Arc<Builtin>>>,
}

impl ClientCache {
    /// Forgets the connections (after the settings changed).
    pub async fn reset(&self) {
        self.remote.lock().await.clear();
        self.stop_builtin().await;
    }

    /// The integrated client, when it runs.
    pub async fn running_builtin(&self) -> Option<Arc<Builtin>> {
        self.builtin.lock().await.clone()
    }

    /// Closes the integrated client, keeping where its downloads are.
    pub async fn stop_builtin(&self) {
        let mut builtin = self.builtin.lock().await;
        if let Some(client) = builtin.take()
            && tokio::time::timeout(STOP_TIMEOUT, client.stop())
                .await
                .is_err()
        {
            tracing::warn!("the integrated client did not close in time");
        }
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
    /// The chosen client, connected lazily.
    pub async fn torrent_client(&self) -> CommandResult<(DownloadClient, Arc<dyn TorrentClient>)> {
        let client = download_clients::get_default(&self.db)
            .await?
            .filter(|client| client.enabled)
            .ok_or_else(not_configured)?;
        let connector = self.connect(&client).await?;
        Ok((client, connector))
    }

    /// The client a download was given to, even when another one is chosen since.
    pub async fn client_of(
        &self,
        download: &Download,
    ) -> CommandResult<(DownloadClient, Arc<dyn TorrentClient>)> {
        if let Some(id) = download.client_id {
            return self.client_by_id(id).await;
        }
        let client = download_clients::get_default(&self.db)
            .await?
            .ok_or_else(not_configured)?;
        let connector = self.connect(&client).await?;
        Ok((client, connector))
    }

    /// A saved client, chosen or not.
    pub async fn client_by_id(
        &self,
        id: i64,
    ) -> CommandResult<(DownloadClient, Arc<dyn TorrentClient>)> {
        let client = download_clients::get(&self.db, id).await?;
        let connector = self.connect(&client).await?;
        Ok((client, connector))
    }

    async fn connect(&self, client: &DownloadClient) -> CommandResult<Arc<dyn TorrentClient>> {
        if client.kind == download_clients::BUILTIN {
            return Ok(self.builtin().await?);
        }
        let credentials = stored_credentials(self, client)?;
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
        let mut current = self.clients.remote.lock().await;
        if let Some((cached_key, cached)) = current.get(&client.id)
            && *cached_key == key
        {
            return Ok(cached.clone());
        }
        let connector = build_client(config)?;
        current.insert(client.id, (key, connector.clone()));
        Ok(connector)
    }

    /// The integrated client, started with its saved settings when it does not run.
    pub async fn builtin(&self) -> CommandResult<Arc<Builtin>> {
        let mut running = self.clients.builtin.lock().await;
        if let Some(client) = running.as_ref() {
            return Ok(client.clone());
        }
        let saved = download_clients::find_kind(&self.db, download_clients::BUILTIN)
            .await?
            .ok_or_else(not_configured)?;
        let config = self.builtin_config(&saved)?;
        let settings_port = config.engine.port;
        let started = match Builtin::start(self.db.clone(), config.clone()).await {
            Ok(started) => started,
            // a computer without IPv6 cannot listen on its addresses
            Err(error) => {
                tracing::warn!(%error, "starting the integrated client on IPv4 only");
                let mut config = config;
                config.engine.listen_ip = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
                Builtin::start(self.db.clone(), config)
                    .await
                    .map_err(gd_clients::ClientError::from)?
            }
        };
        let started = Arc::new(started);
        tracing::info!(port = settings_port, "integrated client started");
        *running = Some(started.clone());
        Ok(started)
    }

    fn builtin_config(&self, saved: &DownloadClient) -> CommandResult<BuiltinConfig> {
        let settings = &saved.builtin;
        let proxy = match &settings.proxy {
            Some(address) => {
                let account = stored_credentials(self, saved)?.unwrap_or_default();
                Some(
                    proxy_url(address, &account.username, &account.password)
                        .map_err(gd_clients::ClientError::from)?,
                )
            }
            None => None,
        };
        let bytes = |kib: Option<u32>| kib.map(|kib| kib.saturating_mul(1024));
        let mut config = BuiltinConfig::new(EngineConfig {
            data_dir: self.data_dir.join(BUILTIN_DATA),
            version: self.app.package_info().version.to_string(),
            listen_ip: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            port: settings.listen_port,
            upnp: settings.upnp,
            download_limit: bytes(settings.download_limit),
            upload_limit: bytes(settings.upload_limit),
            proxy,
            discovery: true,
        });
        config.folder = saved.save_path.as_ref().map(PathBuf::from);
        config.ratio_limit = settings.ratio_limit;
        config.seed_limit = settings
            .seed_minutes
            .map(|minutes| Duration::from_secs(u64::from(minutes) * 60));
        Ok(config)
    }
}

fn not_configured() -> CommandError {
    CommandError::new(
        "client.not_configured",
        "No torrent client is configured (Settings → Torrent client).",
    )
}

/// Starts the integrated client when it is chosen or still has torrents, then makes it
/// follow its queue.
pub fn spawn_builtin(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let chosen = download_clients::get_default(&state.db)
            .await
            .is_ok_and(|client| {
                client.is_some_and(|client| client.kind == download_clients::BUILTIN)
            });
        let holds = builtin_torrents::list(&state.db)
            .await
            .is_ok_and(|torrents| !torrents.is_empty());
        if (chosen || holds)
            && let Err(error) = state.builtin().await
        {
            tracing::warn!(code = %error.code, "the integrated client did not start");
        }
        loop {
            if let Some(client) = state.clients.running_builtin().await
                && let Err(error) = client.tick().await
            {
                tracing::warn!(%error, "the queue of the integrated client failed");
            }
            tokio::time::sleep(TICK).await;
        }
    });
}
