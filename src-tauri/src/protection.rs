//! Password-protected releases: label of the download and of the release, memory for the
//! next searches, Activity. Such a release is neither blocked nor judged malicious: the
//! user is told that a password will be asked at installation.

use std::path::{Path, PathBuf};

use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::db::Database;
use gd_core::downloads::{self, Download};
use gd_core::error::CoreResult;
use gd_core::protected_releases::{self, Protection, Source};
use gd_core::releases;
use gd_core::secrets::names;
use gd_core::security_reports::{self, KIND_STATIC};
use gd_install::InstallerKind;
use gd_install::detect;
use gd_install::progress::Silent;
use gd_security::archives::{self, ArchiveKind};
use gd_security::static_analysis::StaticInput;
use serde_json::json;
use tauri::{AppHandle, Manager};

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Labels a download and its release as a password-protected archive and remembers the
/// release. `note` is the path of the note giving the password, when there is one.
pub async fn mark(
    db: &Database,
    download: &Download,
    source: Source,
    note: Option<&str>,
) -> CoreResult<()> {
    let protection = match source {
        Source::Note => Protection::Probable,
        Source::Archive => Protection::Confirmed,
    };
    let newly = download.protection.as_deref() != Some(Protection::Confirmed.as_str())
        && download.protection.as_deref() != Some(protection.as_str());
    downloads::set_protection(db, download.id, protection, note).await?;
    let release = releases::get(db, download.release_id).await?;
    releases::set_protection(db, release.id, protection).await?;
    protected_releases::record(
        db,
        release.info_hash.as_deref(),
        &release.title,
        release.indexer_id,
        source,
    )
    .await?;
    if newly {
        activity::record_quietly(
            db,
            NewActivity::new(
                ActivityKind::ReleaseSent,
                format!("{} is a password-protected archive", download.release_title),
            )
            .game(download.game_id)
            .level(ActivityLevel::Info)
            .data(json!({
                "title": download.game_title,
                "release": download.release_title,
                "protection": protection.as_str(),
            })),
        )
        .await;
    }
    Ok(())
}

/// Password of the protected archives of a download, kept in the Windows Credential Manager.
pub fn password(state: &AppState, download_id: i64) -> Option<String> {
    match state
        .secrets
        .get(&names::download_archive_password(download_id))
    {
        Ok(password) => password,
        Err(error) => {
            tracing::warn!(download_id, %error, "cannot read the archive password");
            None
        }
    }
}

/// Deletes the archive password of a download (removed download or game).
pub fn forget_password(state: &AppState, download_id: i64) {
    if let Err(error) = state
        .secrets
        .delete(&names::download_archive_password(download_id))
    {
        tracing::warn!(download_id, %error, "cannot delete the archive password");
    }
}

/// Whether the archives of a download are known to be protected and no password is kept.
pub fn needs_password(state: &AppState, download: &Download) -> bool {
    download.protection.as_deref() == Some(Protection::Confirmed.as_str())
        && password(state, download.id).is_none()
}

/// Password-protected archives of a download (first volumes).
fn protected_archives(content: &Path) -> Vec<(InstallerKind, PathBuf)> {
    let files: Vec<PathBuf> = if content.is_file() {
        vec![content.to_path_buf()]
    } else {
        gd_install::fsops::list_files(content, 3, &[])
            .into_iter()
            .map(|(path, _)| path)
            .collect()
    };
    files
        .into_iter()
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| detect::is_first_volume(&name.to_string_lossy()))
        })
        .filter_map(|path| {
            let kind = detect::file_kind(&path)?;
            let archive = match kind {
                InstallerKind::Zip => ArchiveKind::Zip,
                InstallerKind::SevenZip => ArchiveKind::SevenZip,
                InstallerKind::Rar => ArchiveKind::Rar,
                _ => return None,
            };
            matches!(archives::is_encrypted(&path, archive), Ok(true)).then_some((kind, path))
        })
        .collect()
}

/// Checks the password of a protected download: its archives are extracted with it into a
/// temporary folder, the extracted files get a static analysis (report `unlocked`), then
/// the folder is deleted and the password kept in the Windows Credential Manager for the
/// test and the installation. A wrong password gives the error `install_wrong_password`.
/// Returns the id of the report.
pub async fn unlock(app: &AppHandle, download_id: i64, password: String) -> CommandResult<i64> {
    let state = app.state::<AppState>();
    let download = downloads::get(&state.db, download_id).await?;
    let (content, _) = crate::installation::download_paths(&download)?;
    let library = state.library_dir().await?;
    let folder = library
        .join(crate::installation::WORK_FOLDER)
        .join(format!("unlock-{download_id}"));
    // Extraction and analysis are disk and CPU intensive: one at a time.
    let _guard = state.analysis_lock.lock().await;
    let key = password.clone();
    let target = folder.clone();
    let extracted = tauri::async_runtime::spawn_blocking(move || {
        gd_install::fsops::remove_dir(&target);
        let archives = protected_archives(&content);
        for (index, (kind, path)) in archives.iter().enumerate() {
            gd_install::extract::extract(
                *kind,
                path,
                &target.join(index.to_string()),
                &Silent,
                Some(key.as_str()),
            )?;
        }
        Ok::<usize, gd_install::InstallError>(archives.len())
    })
    .await
    .map_err(|error| CommandError::internal(error.to_string()))?;
    let count = match extracted {
        Ok(count) => count,
        Err(error) => {
            gd_install::fsops::remove_dir(&folder);
            return Err(error.into());
        }
    };
    if count == 0 {
        gd_install::fsops::remove_dir(&folder);
        return Err(CommandError::new(
            "unlock.not_protected",
            "No password-protected archive was found in this download.",
        ));
    }
    state
        .secrets
        .set(&names::download_archive_password(download_id), &password)?;
    // The archives were found encrypted: the label is confirmed, even when the static
    // analysis of the download did not run.
    mark(&state.db, &download, Source::Archive, None).await?;

    let report_id =
        security_reports::start(&state.db, download_id, KIND_STATIC, Some(MODE_UNLOCKED)).await?;
    let input = StaticInput {
        content_path: folder.clone(),
        base_path: folder.clone(),
        excluded: Vec::new(),
        declared_size: None,
        defender: true,
    };
    let result = crate::analysis::analyse(app, &download, report_id, input).await;
    gd_install::fsops::remove_dir(&folder);
    if let Err(error) = result {
        crate::analysis::record_failure(app, report_id, download.game_id, &error).await;
        return Err(error);
    }
    Ok(report_id)
}

/// Mode of the static report of the files extracted from protected archives.
pub const MODE_UNLOCKED: &str = "unlocked";

/// Note giving the password, shown in the password window (text only, 4 KB at most).
pub async fn note(state: &AppState, download_id: i64) -> CommandResult<Option<String>> {
    let download = downloads::get(&state.db, download_id).await?;
    let (Some(note), Some(base)) = (download.password_note, download.save_path) else {
        return Ok(None);
    };
    let path = gd_install::fsops::safe_join(Path::new(&base), &note)?;
    let text = tauri::async_runtime::spawn_blocking(move || {
        std::fs::read(&path).ok().map(|bytes| {
            let bytes = &bytes[..bytes.len().min(NOTE_LIMIT)];
            String::from_utf8_lossy(bytes).into_owned()
        })
    })
    .await
    .map_err(|error| CommandError::internal(error.to_string()))?;
    Ok(text)
}

/// Longest note shown.
const NOTE_LIMIT: usize = 4_096;
