//! Sandboxie status, installation of the bundled installer and cleanup of test boxes.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use gd_common::win::quiet_command;
use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_sandbox::install::{self, InstallerPin};
use gd_sandbox::{Sandboxie, SandboxieStatus};
use serde::Serialize;
use tauri::path::BaseDirectory;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::state::AppState;

/// Maximum duration of the Sandboxie installation.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Bundled installer, as shown in the interface.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundledInstaller {
    pub edition: String,
    pub version: String,
    pub file_name: String,
    pub license: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxieView {
    pub status: SandboxieStatus,
    pub bundled: Option<BundledInstaller>,
    /// The bundled installer updates the installed version.
    pub outdated: bool,
    pub installing: bool,
}

impl From<gd_sandbox::SandboxError> for CommandError {
    fn from(error: gd_sandbox::SandboxError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}

/// Folder holding the content of the test boxes.
pub fn box_root(state: &AppState) -> PathBuf {
    state.data_dir.join("sandbox")
}

/// File that keeps the setting of the network filter as it was before a test.
pub fn previous_filter(box_root: &Path) -> PathBuf {
    box_root.join("network-filter")
}

pub(crate) fn resource(app: &AppHandle, name: &str) -> Option<PathBuf> {
    app.path()
        .resolve(format!("resources/{name}"), BaseDirectory::Resource)
        .ok()
        .filter(|path| path.is_file())
}

/// Pin file and installer bundled with the application (absent in development builds).
fn bundled(app: &AppHandle) -> Option<(InstallerPin, PathBuf)> {
    let pin = install::read_pin(&resource(app, "sandboxie.json")?).ok()?;
    let installer = resource(app, &pin.file_name)?;
    Some((pin, installer))
}

async fn detect() -> CommandResult<SandboxieStatus> {
    tauri::async_runtime::spawn_blocking(install::detect)
        .await
        .map_err(|e| CommandError::internal(e.to_string()))
}

pub async fn view(app: &AppHandle) -> CommandResult<SandboxieView> {
    let state = app.state::<AppState>();
    let status = detect().await?;
    let pin = bundled(app).map(|(pin, _)| pin);
    Ok(SandboxieView {
        outdated: pin.as_ref().is_some_and(|pin| status.is_older_than(pin)),
        status,
        bundled: pin.map(|pin| BundledInstaller {
            edition: pin.edition,
            version: pin.version,
            file_name: pin.file_name,
            license: pin.license,
        }),
        installing: state.sandboxie_installing.load(Ordering::Relaxed),
    })
}

/// Installs the bundled Sandboxie Classic (UAC prompt), or updates an older one.
pub async fn install_bundled(app: &AppHandle) -> CommandResult<SandboxieView> {
    let state = app.state::<AppState>();
    let status = detect().await?;
    let bundled = bundled(app);
    let is_older = |(pin, _): &(InstallerPin, PathBuf)| status.is_older_than(pin);
    if status.installed && !bundled.as_ref().is_some_and(is_older) {
        return view(app).await;
    }
    if !state.tests.snapshot().is_empty() {
        return Err(CommandError::new(
            "sandbox.busy",
            "An isolated test is running: Sandboxie can be updated once it is finished.",
        ));
    }
    let (pin, installer) = bundled.ok_or_else(|| {
        CommandError::new(
            "sandbox_installer_missing",
            "The Sandboxie installer is not bundled with this build.",
        )
    })?;
    if state.sandboxie_installing.swap(true, Ordering::SeqCst) {
        return Err(CommandError::new(
            "sandbox.installing",
            "Sandboxie is already being installed.",
        ));
    }
    let _ = app.emit(events::SANDBOXIE_CHANGED, ());
    let version = pin.version.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        install::install(&installer, &pin, INSTALL_TIMEOUT)
    })
    .await
    .map_err(|e| CommandError::internal(e.to_string()));
    state.sandboxie_installing.store(false, Ordering::SeqCst);
    let _ = app.emit(events::SANDBOXIE_CHANGED, ());
    match result? {
        Ok(status) => {
            activity::record_quietly(
                &state.db,
                NewActivity::new(
                    ActivityKind::SettingsChanged,
                    format!("Sandboxie Classic {version} installed"),
                )
                .level(ActivityLevel::Success)
                .data(serde_json::json!({ "sandboxie": status })),
            )
            .await;
            view(app).await
        }
        Err(error) => {
            activity::record_quietly(
                &state.db,
                NewActivity::new(
                    ActivityKind::Error,
                    format!("Sandboxie installation failed: {error}"),
                )
                .level(ActivityLevel::Error)
                .data(serde_json::json!({ "code": error.code() })),
            )
            .await;
            Err(error.into())
        }
    }
}

/// Removes the test boxes left by an interrupted session, then puts the network filter of
/// Sandboxie back as it was.
pub fn cleanup_leftovers(app: &AppHandle) {
    let state = app.state::<AppState>();
    let root = box_root(&state);
    let probe = crate::testing::probe_path(app);
    tauri::async_runtime::spawn_blocking(move || {
        let status = install::detect();
        if let (true, Some(folder)) = (status.is_ready(), status.root) {
            let sandboxie = Sandboxie::new(folder);
            match sandboxie.leftover_boxes() {
                Ok(boxes) => {
                    for name in boxes {
                        tracing::info!(box_name = %name, "removing a test box left by a previous session");
                        if let Err(error) = sandboxie.remove_box(&name, &root) {
                            tracing::warn!(box_name = %name, %error, "could not remove a test box");
                        }
                    }
                }
                Err(error) => tracing::warn!(%error, "could not list the Sandboxie boxes"),
            }
            let previous = previous_filter(&root);
            if let (true, Some(probe)) = (previous.is_file(), probe) {
                let restored = quiet_command(probe)
                    .args(["restore-filter", "--sandboxie"])
                    .arg(sandboxie.root())
                    .arg("--previous")
                    .arg(&previous)
                    .status();
                tracing::info!(?restored, "network filter of an interrupted test put back");
            }
        }
        gd_sandbox::control::cleanup_box_folders(&root, None);
    });
}
