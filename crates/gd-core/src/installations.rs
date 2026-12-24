//! Installed games: folder, chosen executable and play time.

use serde::Serialize;

use crate::components::{self, ComponentKind, NewComponent, Snapshot};
use crate::db::Database;
use crate::downloads;
use crate::error::{CoreError, CoreResult};
use crate::games::{self, GameStatus};
use crate::security_reports;
use crate::time::now_ms;
use crate::version::GameVersion;

/// Where the installed version is known from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum VersionSource {
    /// Name of the installed release.
    Release,
    /// Written by the GOG installer.
    Gog,
    /// Given by the user.
    User,
}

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
    pub version: Option<String>,
    pub build: Option<String>,
    pub version_source: Option<VersionSource>,
}

impl Installation {
    pub fn game_version(&self) -> GameVersion {
        GameVersion::new(self.version.clone(), self.build.clone())
    }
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
    pub arguments: Option<String>,
    pub installer_kind: Option<String>,
    /// Name of the installed release, or of the folder found.
    pub title: String,
    pub version: GameVersion,
    pub version_source: Option<VersionSource>,
    /// DLC that the release holds with the game.
    pub dlc_appid: Option<i64>,
    /// Backup of the version it replaces.
    pub backup: Option<(String, Snapshot)>,
    /// Found by the analysis of the games folder (instead of installed by GameDweller).
    pub found_by_scan: bool,
}

const SELECT: &str = "SELECT id, game_id, download_id, path, executable, arguments, \
     installer_kind, installed_at, playtime_seconds, last_played_at, origin, missing, version, \
     build, version_source FROM installations";

/// Saves the installation of a game, replacing a previous one with its updates and DLC (the
/// play time is kept).
pub async fn save(db: &Database, installation: &NewInstallation) -> CoreResult<Installation> {
    if installation.path.trim().is_empty() {
        return Err(CoreError::Invalid(
            "an installation needs a folder".to_owned(),
        ));
    }
    let version = &installation.version;
    let mut tx = db.pool().begin().await?;
    sqlx::query(
        "INSERT INTO installations (game_id, download_id, path, executable, installer_kind, \
         installed_at, origin, version, build, version_source, arguments) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
         ON CONFLICT (game_id) DO UPDATE SET download_id = excluded.download_id, \
         path = excluded.path, executable = excluded.executable, arguments = excluded.arguments, \
         installer_kind = excluded.installer_kind, installed_at = excluded.installed_at, \
         origin = excluded.origin, missing = 0, version = excluded.version, \
         build = excluded.build, version_source = excluded.version_source",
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
    .bind(&version.version)
    .bind(&version.build)
    .bind(installation.version_source.filter(|_| version.is_known()))
    .bind(&installation.arguments)
    .execute(&mut *tx)
    .await?;
    components::delete_all(&mut tx, installation.game_id).await?;
    let base = NewComponent {
        kind: ComponentKind::Base,
        title: installation.title.clone(),
        version: version.clone(),
        dlc_appid: installation.dlc_appid,
        download_id: installation.download_id,
        backup: installation.backup.clone(),
    };
    components::insert(&mut tx, installation.game_id, &base).await?;
    tx.commit().await?;
    required(db, installation.game_id).await
}

/// The installation of a game that must have one.
async fn required(db: &Database, game_id: i64) -> CoreResult<Installation> {
    get_for_game(db, game_id)
        .await?
        .ok_or_else(|| CoreError::NotFound(format!("installation of game #{game_id}")))
}

/// Records an update or a DLC applied over the installation of a game: the content, the
/// version of the game when it changed (possibly to an unknown one), and the program that
/// starts it. Returns the id of the content.
pub async fn update(
    db: &Database,
    game_id: i64,
    component: &NewComponent,
    version: Option<&GameVersion>,
    executable: Option<&str>,
) -> CoreResult<i64> {
    let mut tx = db.pool().begin().await?;
    let id = components::insert(&mut tx, game_id, component).await?;
    if let Some(version) = version {
        sqlx::query(
            "UPDATE installations SET version = ?1, build = ?2, version_source = ?3 \
             WHERE game_id = ?4",
        )
        .bind(&version.version)
        .bind(&version.build)
        .bind(version.is_known().then_some(VersionSource::Release))
        .bind(game_id)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE installations SET executable = ?1, missing = 0 WHERE game_id = ?2")
        .bind(executable)
        .bind(game_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id)
}

/// Changes the installed version; an unknown one has no source.
pub async fn set_version(
    db: &Database,
    game_id: i64,
    version: &GameVersion,
    source: VersionSource,
) -> CoreResult<Installation> {
    sqlx::query(
        "UPDATE installations SET version = ?1, build = ?2, version_source = ?3 WHERE game_id = ?4",
    )
    .bind(&version.version)
    .bind(&version.build)
    .bind(version.is_known().then_some(source))
    .bind(game_id)
    .execute(db.pool())
    .await?;
    required(db, game_id).await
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
    sqlx::query("UPDATE installations SET executable = ?1, arguments = ?2 WHERE game_id = ?3")
        .bind(executable)
        .bind(arguments)
        .bind(game_id)
        .execute(db.pool())
        .await?;
    required(db, game_id).await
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
    async fn the_version_and_the_contents_are_recorded() {
        let (db, game_id) = setup().await;
        let mut installed = NewInstallation {
            game_id,
            path: r"D:\Jeux\Hades".into(),
            title: "Hades.v1.2-GRP".into(),
            version: GameVersion::new(Some("1.2".into()), None),
            version_source: Some(VersionSource::Release),
            ..NewInstallation::default()
        };
        let saved = save(&db, &installed).await.unwrap();
        assert_eq!(saved.version.as_deref(), Some("1.2"));
        assert_eq!(saved.version_source, Some(VersionSource::Release));
        let update = NewComponent {
            kind: ComponentKind::Update,
            title: "Hades.Update.v1.3-GRP".into(),
            version: GameVersion::new(Some("1.3".into()), None),
            ..NewComponent::default()
        };
        components::add(&db, game_id, &update).await.unwrap();
        let kinds = async || {
            let list = components::list(&db, game_id).await.unwrap();
            list.into_iter().map(|c| c.kind).collect::<Vec<_>>()
        };
        assert_eq!(kinds().await, [ComponentKind::Base, ComponentKind::Update]);

        let typed = GameVersion::from_input("Build 12345").unwrap();
        let changed = set_version(&db, game_id, &typed, VersionSource::User)
            .await
            .unwrap();
        assert_eq!(changed.version, None);
        assert_eq!(changed.game_version(), typed);
        assert_eq!(changed.version_source, Some(VersionSource::User));
        let unknown = set_version(&db, game_id, &GameVersion::default(), VersionSource::User)
            .await
            .unwrap();
        assert_eq!(unknown.version_source, None);

        // Installed again: only the base game is there.
        installed.version = GameVersion::default();
        let saved = save(&db, &installed).await.unwrap();
        assert_eq!(saved.version_source, None);
        assert_eq!(kinds().await, [ComponentKind::Base]);
        delete_for_game(&db, game_id).await.unwrap();
        assert!(kinds().await.is_empty());
        assert!(components::add(&db, game_id, &update).await.is_err());
    }

    #[tokio::test]
    async fn an_update_is_recorded_then_undone() {
        let (db, game_id) = setup().await;
        let (release_id, client_id) = release_and_client(&db, game_id, "Hades.v1.2-GRP").await;
        let base = downloads::insert(&db, release_id, game_id, client_id, "aaaa")
            .await
            .unwrap();
        let installed = NewInstallation {
            game_id,
            download_id: Some(base.id),
            path: r"D:\Jeux\Hades".into(),
            executable: Some("Hades.exe".into()),
            arguments: Some("-windowed".into()),
            title: "Hades.v1.2-GRP".into(),
            version: GameVersion::new(Some("1.2".into()), None),
            version_source: Some(VersionSource::Release),
            ..NewInstallation::default()
        };
        save(&db, &installed).await.unwrap();
        add_playtime(&db, game_id, 100).await.unwrap();
        let before = components::snapshot(&db, game_id).await.unwrap().unwrap();
        assert_eq!(before.game_version().label().as_deref(), Some("1.2"));

        let patch = NewComponent {
            kind: ComponentKind::Update,
            title: "Hades.Update.v1.3-GRP".into(),
            version: GameVersion::new(Some("1.3".into()), None),
            backup: Some(("20261224".into(), before.clone())),
            ..NewComponent::default()
        };
        let id = update(
            &db,
            game_id,
            &patch,
            Some(&patch.version),
            Some("x64/Hades.exe"),
        )
        .await
        .unwrap();
        components::set_files(&db, id, &["x64/Hades.exe".into()])
            .await
            .unwrap();
        let current = get_for_game(&db, game_id).await.unwrap().unwrap();
        assert_eq!(current.version.as_deref(), Some("1.3"));
        assert_eq!(current.executable.as_deref(), Some("x64/Hades.exe"));
        assert_eq!(current.arguments.as_deref(), Some("-windowed"));
        assert_eq!(current.download_id, Some(base.id));
        let contents = components::list(&db, game_id).await.unwrap();
        assert_eq!(contents[1].backup.as_deref(), Some("20261224"));
        assert_eq!(contents[1].files, ["x64/Hades.exe"]);
        // A DLC does not change the version.
        let dlc = NewComponent {
            kind: ComponentKind::Dlc,
            title: "Hades.DLC-GRP".into(),
            ..NewComponent::default()
        };
        update(&db, game_id, &dlc, None, Some("x64/Hades.exe"))
            .await
            .unwrap();
        let current = get_for_game(&db, game_id).await.unwrap().unwrap();
        assert_eq!(current.version.as_deref(), Some("1.3"));
        let unknown = NewComponent {
            kind: ComponentKind::Update,
            title: "Hades.Hotfix-GRP".into(),
            ..NewComponent::default()
        };
        update(&db, game_id, &unknown, Some(&unknown.version), None)
            .await
            .unwrap();
        let current = get_for_game(&db, game_id).await.unwrap().unwrap();
        assert!(!current.game_version().is_known());

        // Back, after the download of the base game was deleted.
        let previous = components::previous(&db, id).await.unwrap().unwrap();
        assert_eq!(previous, before);
        downloads::delete(&db, base.id).await.unwrap();
        components::restore(&db, game_id, &previous).await.unwrap();
        let current = get_for_game(&db, game_id).await.unwrap().unwrap();
        assert_eq!(current.version.as_deref(), Some("1.2"));
        assert_eq!(current.executable.as_deref(), Some("Hades.exe"));
        assert_eq!(current.download_id, None);
        assert_eq!(current.playtime_seconds, 100);
        let contents = components::list(&db, game_id).await.unwrap();
        assert_eq!(contents.len(), 1);
        assert_eq!(contents[0].title, "Hades.v1.2-GRP");
        assert_eq!(contents[0].installed_at, before.contents[0].installed_at);
    }

    #[tokio::test]
    async fn a_dlc_is_marked_once_and_only_a_mark_is_removed() {
        let (db, game_id) = setup().await;
        assert!(components::mark_dlc(&db, game_id, 7, "DLC").await.is_err());
        let installed = NewInstallation {
            game_id,
            path: r"D:\Jeux\Hades".into(),
            dlc_appid: Some(5),
            ..NewInstallation::default()
        };
        save(&db, &installed).await.unwrap();
        let own = NewComponent {
            kind: ComponentKind::Dlc,
            title: "Hades.DLC-GRP".into(),
            dlc_appid: Some(6),
            ..NewComponent::default()
        };
        let id = components::add(&db, game_id, &own).await.unwrap();
        components::set_files(&db, id, &["dlc.pak".into()])
            .await
            .unwrap();
        for appid in [6, 7, 7] {
            components::mark_dlc(&db, game_id, appid, "DLC")
                .await
                .unwrap();
        }
        let dlcs = async || {
            let list = components::list(&db, game_id).await.unwrap();
            list.into_iter()
                .map(|c| (c.dlc_appid, c.is_mark()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            dlcs().await,
            [(Some(5), false), (Some(6), false), (Some(7), true)]
        );
        for appid in [5, 6, 7] {
            components::unmark_dlc(&db, game_id, appid).await.unwrap();
        }
        assert_eq!(dlcs().await, [(Some(5), false), (Some(6), false)]);
    }

    #[tokio::test]
    async fn only_the_last_backup_is_kept() {
        let (db, game_id) = setup().await;
        let installed = NewInstallation {
            game_id,
            path: r"D:\Jeux\Hades".into(),
            ..NewInstallation::default()
        };
        save(&db, &installed).await.unwrap();
        let snapshot = components::snapshot(&db, game_id).await.unwrap().unwrap();
        let mut last = 0;
        for name in ["a", "b"] {
            let patch = NewComponent {
                kind: ComponentKind::Update,
                title: name.into(),
                backup: Some((name.into(), snapshot.clone())),
                ..NewComponent::default()
            };
            last = update(&db, game_id, &patch, None, None).await.unwrap();
        }
        let kept = async || {
            let list = components::list(&db, game_id).await.unwrap();
            list.into_iter()
                .filter_map(|c| c.backup)
                .collect::<Vec<_>>()
        };
        components::clear_backups(&db, game_id, Some(last))
            .await
            .unwrap();
        assert_eq!(kept().await, ["b"]);
        components::clear_backups(&db, game_id, None).await.unwrap();
        assert!(kept().await.is_empty());
        assert_eq!(components::previous(&db, last).await.unwrap(), None);
        assert_eq!(components::snapshot(&db, 99).await.unwrap(), None);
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
