//! Components of Windows a game needs (Visual C++, old DirectX libraries): what this computer
//! lacks, and their installation from the site of Microsoft when the user asks for it. The
//! installers delivered with a game are never started outside of the sandbox.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use gd_common::sync::lock;
use gd_common::win::{ElevationError, run_elevated};
use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::downloads::{self, Download};
use gd_core::installations::{self, Installation};
use gd_core::security_reports::{self, KIND_SANDBOX};
use gd_indexers::reqwest;
use gd_install::prerequisites::{
    self, AntiCheat, Installed, Installer, Lacking, Prerequisite, Requirements, System,
};
use gd_security::authenticode::{self, SignatureStatus};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::state::AppState;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest download, then longest installation (DirectX downloads its files itself).
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(20 * 60);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// Largest installer accepted: those of Microsoft hold less than 30 MB.
const MAX_INSTALLER_BYTES: u64 = 100 * 1024 * 1024;
/// Name in the certificate of the programs of Microsoft.
const PUBLISHER: &str = "Microsoft Corporation";

/// What a game lacks on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameRequirements {
    pub lacking: Vec<Lacking>,
    /// The program of the game was read. When it is still in an archive or an installer, only
    /// Visual C++, which most games need, is checked.
    pub known: bool,
    pub anti_cheat: Option<AntiCheat>,
}

/// Step of the installation of a component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Downloading,
    Installing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrerequisiteProgress {
    pub prerequisite: Prerequisite,
    pub phase: Phase,
    /// Progress of the download, when the size is known.
    pub percent: Option<u8>,
}

/// The component being installed, one at a time.
#[derive(Default)]
pub struct PrerequisiteInstall(Mutex<Option<PrerequisiteProgress>>);

impl PrerequisiteInstall {
    pub fn snapshot(&self) -> Option<PrerequisiteProgress> {
        *lock(&self.0)
    }

    /// Reserves the installation; `false` when another one is in progress.
    fn begin(&self, progress: PrerequisiteProgress) -> bool {
        let mut current = lock(&self.0);
        let is_free = current.is_none();
        if is_free {
            *current = Some(progress);
        }
        is_free
    }

    /// Records the progress; `false` when nothing changed.
    fn set(&self, progress: Option<PrerequisiteProgress>) -> bool {
        let mut current = lock(&self.0);
        let has_changed = *current != progress;
        *current = progress;
        has_changed
    }
}

/// Reads the needs of a game from its installed program, or from its downloaded folder.
fn read_needs(
    installation: Option<&Installation>,
    download: Option<&Download>,
    system: &System,
) -> Option<Requirements> {
    if let Some(installation) = installation {
        let folder = Path::new(&installation.path);
        let executable = folder.join(installation.executable.as_ref()?);
        return executable
            .is_file()
            .then(|| prerequisites::requirements(folder, &executable, system));
    }
    let download = download?;
    let (content, _) = crate::installation::download_paths(download).ok()?;
    if !content.is_dir() {
        return None;
    }
    let found = gd_install::find_executables(&content, &download.game_title);
    let executable = &found.best()?.path;
    Some(prerequisites::requirements(&content, executable, system))
}

/// What a game installed or downloaded lacks on this computer.
pub async fn of_game(state: &AppState, game_id: i64) -> CommandResult<GameRequirements> {
    let installation = installations::get_for_game(&state.db, game_id).await?;
    let download = downloads::list_for_game(&state.db, game_id)
        .await?
        .into_iter()
        .filter(|download| download.state == downloads::state::COMPLETED)
        .max_by_key(|download| download.id);
    if installation.is_none() && download.is_none() {
        return Ok(GameRequirements::default());
    }
    // The last isolated test read the program of a game delivered in an archive.
    let tested = match &download {
        Some(download) => {
            security_reports::latest_for_download(&state.db, download.id, KIND_SANDBOX).await?
        }
        None => None,
    };
    let tested = tested.and_then(|report| {
        let requirements = report.report.pointer("/probe/requirements")?.clone();
        serde_json::from_value::<Requirements>(requirements).ok()
    });
    tauri::async_runtime::spawn_blocking(move || {
        let Some(system) = System::current() else {
            return GameRequirements::default();
        };
        match read_needs(installation.as_ref(), download.as_ref(), &system).or(tested) {
            Some(requirements) => GameRequirements {
                lacking: system.lacking(&requirements.needs),
                known: true,
                anti_cheat: requirements.anti_cheat,
            },
            None => GameRequirements {
                lacking: Some(Prerequisite::VisualCppX64)
                    .filter(|usual| !system.has_prerequisite(*usual))
                    .map(Lacking::missing)
                    .into_iter()
                    .collect(),
                ..GameRequirements::default()
            },
        }
    })
    .await
    .map_err(|e| CommandError::internal(e.to_string()))
}

fn download_error(error: impl std::fmt::Display) -> CommandError {
    CommandError::new(
        "prerequisite.download",
        format!("The installer could not be downloaded: {error}"),
    )
    .with_detail(Some(error.to_string()))
}

/// Saves an installer in `folder`; `progress` receives the percentage.
async fn fetch(
    client: &reqwest::Client,
    url: &str,
    file: &Path,
    progress: &(dyn Fn(Option<u8>) + Sync),
) -> CommandResult<()> {
    let response = client.get(url).send().await;
    let mut response = response
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| download_error(error.without_url()))?;
    let total = response.content_length().filter(|total| *total > 0);
    let mut output = File::create(file).map_err(download_error)?;
    let mut size = 0u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| download_error(error.without_url()))?
    {
        size += chunk.len() as u64;
        if size > MAX_INSTALLER_BYTES {
            return Err(download_error("the file is too large"));
        }
        output.write_all(&chunk).map_err(download_error)?;
        progress(total.map(|total| u8::try_from(size * 100 / total).unwrap_or(100).min(100)));
    }
    output.sync_all().map_err(download_error)
}

/// Opens a file that nobody can change until it is closed.
fn hold(file: &Path) -> std::io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_SHARE_READ`.
        const SHARE_READ: u32 = 1;
        options.share_mode(SHARE_READ);
    }
    options.open(file)
}

/// Checks that an installer comes from Microsoft, then runs it (UAC prompt).
fn install_verified(file: &Path, installer: Installer) -> CommandResult<Installed> {
    let failed = |detail: String| {
        CommandError::new(
            "prerequisite.failed",
            format!("The installation failed: {detail}"),
        )
        .with_detail(Some(detail))
    };
    let held = hold(file).map_err(|error| failed(error.to_string()))?;
    let signature = authenticode::verify(file);
    if signature.status != SignatureStatus::Valid || signature.signer.as_deref() != Some(PUBLISHER)
    {
        tracing::warn!(?signature, "the installer of a component is refused");
        return Err(CommandError::new(
            "prerequisite.signature",
            "The downloaded installer is not signed by Microsoft: it was not started.",
        ));
    }
    let code =
        run_elevated(file, installer.arguments, INSTALL_TIMEOUT).map_err(|error| match error {
            ElevationError::Refused => CommandError::new("prerequisite.refused", error.to_string()),
            ElevationError::Failed(message) => failed(message),
        })?;
    drop(held);
    let Some(code) = code else {
        return Err(CommandError::new(
            "prerequisite.timeout",
            "The installer is still running.",
        ));
    };
    Installer::outcome(code).ok_or_else(|| failed(format!("code {code}")))
}

/// Downloads, checks and installs a component. The installer is deleted afterwards.
async fn install_in(
    folder: PathBuf,
    prerequisite: Prerequisite,
    report: impl Fn(PrerequisiteProgress) + Sync,
) -> CommandResult<Installed> {
    let installer = prerequisite.installer();
    let client = reqwest::Client::builder()
        .user_agent(gd_indexers::USER_AGENT)
        .https_only(true)
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .timeout(DOWNLOAD_TIMEOUT)
        .build()
        .map_err(download_error)?;
    std::fs::create_dir_all(&folder).map_err(download_error)?;
    let file = folder.join(installer.file_name);
    let fetched = fetch(&client, installer.url, &file, &|percent| {
        report(PrerequisiteProgress {
            prerequisite,
            phase: Phase::Downloading,
            percent,
        });
    })
    .await;
    let result = match fetched {
        Ok(()) => {
            report(PrerequisiteProgress {
                prerequisite,
                phase: Phase::Installing,
                percent: None,
            });
            tauri::async_runtime::spawn_blocking(move || install_verified(&file, installer))
                .await
                .map_err(|e| CommandError::internal(e.to_string()))
                .and_then(|result| result)
        }
        Err(error) => Err(error),
    };
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        tracing::debug!(%error, "the installer of a component is still in use");
    }
    let outcome = result?;
    let is_present = System::current().is_some_and(|system| system.has_prerequisite(prerequisite));
    if outcome == Installed::Done && !is_present {
        return Err(CommandError::new(
            "prerequisite.failed",
            "The component was not found after its installation.",
        )
        .with_detail(Some("not found after its installation".to_owned())));
    }
    Ok(outcome)
}

/// Installs a component on this computer, at the request of the user.
pub async fn install(app: &AppHandle, prerequisite: Prerequisite) -> CommandResult<Installed> {
    let state = app.state::<AppState>();
    let start = PrerequisiteProgress {
        prerequisite,
        phase: Phase::Downloading,
        percent: None,
    };
    if !state.prerequisites.begin(start) {
        return Err(CommandError::new(
            "prerequisite.busy",
            "Another component is being installed.",
        ));
    }
    let emit = || {
        let _ = app.emit(
            events::PREREQUISITES_CHANGED,
            state.prerequisites.snapshot(),
        );
    };
    emit();
    let result = install_in(
        state.data_dir.join("prerequisites"),
        prerequisite,
        |progress| {
            if state.prerequisites.set(Some(progress)) {
                emit();
            }
        },
    )
    .await;
    state.prerequisites.set(None);
    emit();
    let entry = match &result {
        Ok(outcome) => NewActivity::new(
            ActivityKind::SettingsChanged,
            format!("{prerequisite:?} installed ({outcome:?})"),
        )
        .level(ActivityLevel::Success)
        .data(serde_json::json!({ "prerequisite": prerequisite })),
        Err(error) => NewActivity::new(ActivityKind::Error, error.message.clone())
            .level(ActivityLevel::Error)
            .data(serde_json::json!({ "code": error.code, "detail": error.detail })),
    };
    activity::record_quietly(&state.db, entry).await;
    result
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// Answers one request with the given bytes; returns its address.
    async fn serve(answer: Vec<u8>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0u8; 2048]).await;
            socket.write_all(&answer).await.unwrap();
        });
        format!("http://{address}/setup.exe")
    }

    fn file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gd-prerequisite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[tokio::test]
    async fn an_installer_is_saved_with_its_progress() {
        let url = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nMZ12".to_vec()).await;
        let file = file("saved.exe");
        let seen = Mutex::new(Vec::new());
        fetch(&reqwest::Client::new(), &url, &file, &|percent| {
            lock(&seen).push(percent);
        })
        .await
        .unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"MZ12");
        assert_eq!(lock(&seen).last(), Some(&Some(100)));
    }

    #[tokio::test]
    async fn an_error_page_is_not_an_installer() {
        let url = serve(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec()).await;
        let error = fetch(&reqwest::Client::new(), &url, &file("missing.exe"), &|_| {})
            .await
            .unwrap_err();
        assert_eq!(error.code, "prerequisite.download");
        assert!(error.detail.is_some_and(|detail| detail.contains("404")));
    }

    #[test]
    fn an_unsigned_installer_is_never_started() {
        let file = file("unsigned.exe");
        std::fs::write(&file, b"MZ not signed").unwrap();
        let error = install_verified(&file, Prerequisite::DirectX.installer()).unwrap_err();
        assert_eq!(error.code, "prerequisite.signature");
    }

    #[test]
    fn one_installation_at_a_time() {
        let install = PrerequisiteInstall::default();
        let progress = PrerequisiteProgress {
            prerequisite: Prerequisite::DirectX,
            phase: Phase::Downloading,
            percent: None,
        };
        assert!(install.begin(progress));
        assert!(!install.begin(progress));
        assert!(!install.set(Some(progress)));
        assert!(install.set(None));
        assert_eq!(install.snapshot(), None);
    }

    /// Installs DirectX for real: only run by hand on a disposable computer, by starting the test
    /// program itself. The installer of DirectX fails (code -9) in the environment of `cargo test`.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "changes the computer"]
    async fn directx_is_installed_from_microsoft() {
        let folder = file("real");
        let outcome = install_in(folder.clone(), Prerequisite::DirectX, |progress| {
            println!("{progress:?}");
        })
        .await
        .unwrap();
        assert_eq!(outcome, Installed::Done);
        assert!(!folder.exists());
    }
}
