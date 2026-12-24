//! Installed games: folder, chosen executable and play time.

use serde::Serialize;

use crate::db::Database;
use crate::downloads;
use crate::error::{CoreError, CoreResult};
use crate::games::{self, GameStatus};
use crate::security_reports;
use crate::time::now_ms;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    pub id: i64,
    pub game_id: i64,
    pub download_id: Option<i64>,
    /// Installation folder.
    pub path: String,
    /// Main executable, relative to the installation folder.
    pub executable: Option<String>,
    /// Command line arguments passed to the executable.
    pub arguments: Option<String>,
    /// Installation steps (`zip+inno_setup`).
    pub installer_kind: Option<String>,
    pub installed_at: i64,
    pub playtime_seconds: i64,
    pub last_played_at: Option<i64>,
    /// `installed` by GameDweller, or `scan`: found in the games folder (never tested).
    pub origin: String,
    /// The folder was not found by the last analysis of the games folder.
    pub missing: bool,
}

/// Origin of an installation.
pub const ORIGIN_INSTALLED: &str = "installed";
pub const ORIGIN_SCAN: &str = "scan";

/// Data saved after an installation.
#[derive(Debug, Clone, Default)]
pub struct NewInstallation {
    pub game_id: i64,
    pub download_id: Option<i64>,
    pub path: String,
    pub executable: Option<String>,
    pub installer_kind: Option<String>,
    /// Found by the analysis of the games folder (instead of installed by GameDweller).
    pub found_by_scan: bool,
}

const SELECT: &str = "SELECT id, game_id, download_id, path, executable, arguments, \
     installer_kind, installed_at, playtime_seconds, last_played_at, origin, missing \
     FROM installations";

/// Saves the installation of a game, replacing a previous one (the play time is kept).
pub async fn save(db: &Database, installation: &NewInstallation) -> CoreResult<Installation> {
    if installation.path.trim().is_empty() {
        return Err(CoreError::Invalid(
            "an installation needs a folder".to_owned(),
        ));
    }
    sqlx::query(
        "INSERT INTO installations (game_id, download_id, path, executable, installer_kind, \
         installed_at, origin) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT (game_id) DO UPDATE SET download_id = excluded.download_id, \
         path = excluded.path, executable = excluded.executable, arguments = NULL, \
         installer_kind = excluded.installer_kind, installed_at = excluded.installed_at, \
         origin = excluded.origin, missing = 0",
    )
    .bind(installation.game_id)
    .bind(installation.download_id)
    .bind(&installation.path)
    .bind(&installation.executable)
    .bind(&installation.installer_kind)
    .bind(now_ms())
    .bind(if installation.found_by_scan {
        ORIGIN_SCAN
    } else {
        ORIGIN_INSTALLED
    })
    .execute(db.pool())
    .await?;
    get_for_game(db, installation.game_id)
        .await?
        .ok_or_else(|| {
            CoreError::NotFound(format!("installation of game #{}", installation.game_id))
        })
}

pub async fn get_for_game(db: &Database, game_id: i64) -> CoreResult<Option<Installation>> {
    let installation = sqlx::query_as::<_, Installation>(&format!("{SELECT} WHERE game_id = ?1"))
        .bind(game_id)
        .fetch_optional(db.pool())
        .await?;
    Ok(installation)
}

/// Changes the executable and its arguments.
pub async fn set_executable(
    db: &Database,
    game_id: i64,
    executable: &str,
    arguments: Option<&str>,
) -> CoreResult<Installation> {
    let arguments = arguments.map(str::trim).filter(|value| !value.is_empty());
    let result =
        sqlx::query("UPDATE installations SET executable = ?1, arguments = ?2 WHERE game_id = ?3")
            .bind(executable)
            .bind(arguments)
            .bind(game_id)
            .execute(db.pool())
            .await?;
    if result.rows_affected() == 0 {
        return Err(CoreError::NotFound(format!(
            "installation of game #{game_id}"
        )));
    }
    get_for_game(db, game_id)
        .await?
        .ok_or_else(|| CoreError::NotFound(format!("installation of game #{game_id}")))
}

/// Adds play time and records the moment the game was last played.
pub async fn add_playtime(db: &Database, game_id: i64, seconds: i64) -> CoreResult<()> {
    sqlx::query(
        "UPDATE installations SET playtime_seconds = playtime_seconds + ?1, last_played_at = ?2 \
         WHERE game_id = ?3",
    )
    .bind(seconds.max(0))
    .bind(now_ms())
    .bind(game_id)
    .execute(db.pool())
    .await?;
    Ok(())
}

/// Every installation.
pub async fn list(db: &Database) -> CoreResult<Vec<Installation>> {
    Ok(
        sqlx::query_as::<_, Installation>(&format!("{SELECT} ORDER BY id"))
            .fetch_all(db.pool())
            .await?,
    )
}

/// Records whether the folder of an installation was found by the last analysis.
pub async fn set_missing(db: &Database, game_id: i64, missing: bool) -> CoreResult<()> {
    sqlx::query("UPDATE installations SET missing = ?1 WHERE game_id = ?2")
        .bind(missing)
        .bind(game_id)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// After a change of games folder, makes the installations stored under `old` point to the
/// same subfolder of `new` (the files are not moved). Returns the number of installations
/// changed.
pub async fn rebase_paths(db: &Database, old: &str, new: &str) -> CoreResult<usize> {
    let old_root = old.trim().trim_end_matches(['\\', '/']);
    let new_root = new.trim().trim_end_matches(['\\', '/']);
    if old_root.is_empty() || new_root.is_empty() || old_root.eq_ignore_ascii_case(new_root) {
        return Ok(0);
    }
    let mut changed = 0;
    for installation in list(db).await? {
        let path = installation.path.as_str();
        let Some(head) = path.get(..old_root.len()) else {
            continue;
        };
        let rest = &path[old_root.len()..];
        if !head.eq_ignore_ascii_case(old_root)
            || !(rest.is_empty() || rest.starts_with(['\\', '/']))
        {
            continue;
        }
        sqlx::query("UPDATE installations SET path = ?1 WHERE id = ?2")
            .bind(format!("{new_root}{rest}"))
            .bind(installation.id)
            .execute(db.pool())
            .await?;
        changed += 1;
    }
    Ok(changed)
}

/// Forgets the installation of a game (the files are left untouched).
pub async fn delete_for_game(db: &Database, game_id: i64) -> CoreResult<bool> {
    let result = sqlx::query("DELETE FROM installations WHERE game_id = ?1")
        .bind(game_id)
        .execute(db.pool())
        .await?;
    Ok(result.rows_affected() > 0)
}

/// Forgets the installation of a game and puts the game back to the status of its
/// download: "Tested" after a complete isolated test of its completed download, "To
/// analyse" with a completed download, "Wanted" otherwise. Returns the new status.
pub async fn forget(db: &Database, game_id: i64) -> CoreResult<GameStatus> {
    delete_for_game(db, game_id).await?;
    let completed = downloads::list_for_game(db, game_id)
        .await?
        .into_iter()
        .find(|download| download.state == downloads::state::COMPLETED);
    let status = match completed {
        Some(download) => {
            let tested = security_reports::latest_for_download(
                db,
                download.id,
                security_reports::KIND_SANDBOX,
            )
            .await?
            .is_some_and(|report| {
                report.finished_at.is_some() && security_reports::is_complete_test(&report.verdict)
            });
            if tested {
                GameStatus::Tested
            } else {
                GameStatus::ToAnalyze
            }
        }
        None => GameStatus::Wanted,
    };
    games::set_status(db, game_id, status, None).await?;
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{database_with_game, game, release_and_client};

    async fn setup() -> (Database, i64) {
        database_with_game(&game(1_145_360, "Hades")).await
    }

    #[tokio::test]
    async fn save_update_and_playtime() {
        let (db, game_id) = setup().await;
        assert!(get_for_game(&db, game_id).await.unwrap().is_none());
        assert!(
            save(
                &db,
                &NewInstallation {
                    game_id,
                    path: " ".into(),
                    ..NewInstallation::default()
                }
            )
            .await
            .is_err()
        );

        let saved = save(
            &db,
            &NewInstallation {
                game_id,
                path: r"D:\Games\Hades".into(),
                executable: Some("x64/Hades.exe".into()),
                installer_kind: Some("zip+portable".into()),
                ..NewInstallation::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.executable.as_deref(), Some("x64/Hades.exe"));
        assert_eq!(saved.playtime_seconds, 0);

        let changed = set_executable(&db, game_id, "x64/HadesVk.exe", Some("  -vulkan "))
            .await
            .unwrap();
        assert_eq!(changed.executable.as_deref(), Some("x64/HadesVk.exe"));
        assert_eq!(changed.arguments.as_deref(), Some("-vulkan"));

        add_playtime(&db, game_id, 90).await.unwrap();
        add_playtime(&db, game_id, 30).await.unwrap();
        let played = get_for_game(&db, game_id).await.unwrap().unwrap();
        assert_eq!(played.playtime_seconds, 120);
        assert!(played.last_played_at.is_some());

        // Reinstalling keeps the play time.
        let reinstalled = save(
            &db,
            &NewInstallation {
                game_id,
                path: r"E:\Games\Hades".into(),
                executable: None,
                ..NewInstallation::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(reinstalled.id, saved.id);
        assert_eq!(reinstalled.path, r"E:\Games\Hades");
        assert_eq!(reinstalled.playtime_seconds, 120);
        assert_eq!(reinstalled.arguments, None);

        assert!(delete_for_game(&db, game_id).await.unwrap());
        assert!(!delete_for_game(&db, game_id).await.unwrap());
        assert!(set_executable(&db, game_id, "a.exe", None).await.is_err());
    }

    #[tokio::test]
    async fn scan_origin_missing_flag_and_folder_change() {
        let (db, game_id) = setup().await;
        let found = save(
            &db,
            &NewInstallation {
                game_id,
                path: r"D:\Jeux\Hades".into(),
                found_by_scan: true,
                ..NewInstallation::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(found.origin, ORIGIN_SCAN);
        assert!(!found.missing);
        set_missing(&db, game_id, true).await.unwrap();
        assert!(get_for_game(&db, game_id).await.unwrap().unwrap().missing);

        assert_eq!(rebase_paths(&db, r"D:\Jeu", r"E:\Games").await.unwrap(), 0);
        assert_eq!(
            rebase_paths(&db, r"d:\jeux\", r"E:\Games").await.unwrap(),
            1
        );
        assert_eq!(
            get_for_game(&db, game_id).await.unwrap().unwrap().path,
            r"E:\Games\Hades"
        );
        assert_eq!(list(&db).await.unwrap().len(), 1);

        // Installed again by GameDweller: no longer missing, origin updated.
        let installed = save(
            &db,
            &NewInstallation {
                game_id,
                path: r"E:\Games\Hades".into(),
                ..NewInstallation::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(installed.origin, ORIGIN_INSTALLED);
        assert!(!installed.missing);
    }

    #[tokio::test]
    async fn an_installed_game_keeps_its_status_during_its_updates() {
        let (db, game_id) = setup().await;
        let status = async || games::get(&db, game_id).await.unwrap().status;
        let steps = [
            (GameStatus::Downloading, None),
            (GameStatus::ToAnalyze, None),
            (GameStatus::Tested, None),
            (GameStatus::Error, Some("disk full")),
        ];
        for (step, detail) in steps {
            let changed = games::set_transfer_status(&db, game_id, step, detail);
            assert!(changed.await.unwrap());
            assert_eq!(status().await, step);
        }

        let installed = NewInstallation {
            game_id,
            path: r"D:\Jeux\Hades".into(),
            ..NewInstallation::default()
        };
        save(&db, &installed).await.unwrap();
        games::set_status(&db, game_id, GameStatus::Installed, None)
            .await
            .unwrap();
        for (step, detail) in steps {
            let changed = games::set_transfer_status(&db, game_id, step, detail);
            assert!(!changed.await.unwrap());
            let game = games::get(&db, game_id).await.unwrap();
            assert_eq!(game.status, GameStatus::Installed);
            assert_eq!(game.status_detail, None);
        }
    }

    #[tokio::test]
    async fn forgetting_goes_back_to_the_download_status() {
        let (db, game_id) = setup().await;
        let installed = NewInstallation {
            game_id,
            path: r"D:\Jeux\Hades".into(),
            ..NewInstallation::default()
        };
        save(&db, &installed).await.unwrap();
        // No download: the game is wanted again.
        assert_eq!(forget(&db, game_id).await.unwrap(), GameStatus::Wanted);
        assert!(get_for_game(&db, game_id).await.unwrap().is_none());

        let (release_id, client_id) = release_and_client(&db, game_id, "Hades-GRP").await;
        let download = downloads::insert(&db, release_id, game_id, client_id, "abc")
            .await
            .unwrap();
        downloads::set_state(&db, download.id, downloads::state::COMPLETED, None)
            .await
            .unwrap();
        save(&db, &installed).await.unwrap();
        assert_eq!(forget(&db, game_id).await.unwrap(), GameStatus::ToAnalyze);

        let report =
            security_reports::start(&db, download.id, security_reports::KIND_SANDBOX, None)
                .await
                .unwrap();
        security_reports::finish(
            &db,
            report,
            "nothing_detected",
            &serde_json::json!([]),
            &serde_json::json!({}),
        )
        .await
        .unwrap();
        save(&db, &installed).await.unwrap();
        assert_eq!(forget(&db, game_id).await.unwrap(), GameStatus::Tested);
        assert_eq!(
            games::get(&db, game_id).await.unwrap().status,
            GameStatus::Tested
        );
    }
}
