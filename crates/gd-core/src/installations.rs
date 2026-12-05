//! Installed games: folder, chosen executable and play time.

use serde::Serialize;

use crate::db::Database;
use crate::error::{CoreError, CoreResult};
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
}

/// Data saved after an installation.
#[derive(Debug, Clone, Default)]
pub struct NewInstallation {
    pub game_id: i64,
    pub download_id: Option<i64>,
    pub path: String,
    pub executable: Option<String>,
    pub installer_kind: Option<String>,
}

const SELECT: &str = "SELECT id, game_id, download_id, path, executable, arguments, \
     installer_kind, installed_at, playtime_seconds, last_played_at FROM installations";

/// Saves the installation of a game, replacing a previous one (the play time is kept).
pub async fn save(db: &Database, installation: &NewInstallation) -> CoreResult<Installation> {
    if installation.path.trim().is_empty() {
        return Err(CoreError::Invalid(
            "an installation needs a folder".to_owned(),
        ));
    }
    sqlx::query(
        "INSERT INTO installations (game_id, download_id, path, executable, installer_kind, \
         installed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT (game_id) DO UPDATE SET download_id = excluded.download_id, \
         path = excluded.path, executable = excluded.executable, arguments = NULL, \
         installer_kind = excluded.installer_kind, installed_at = excluded.installed_at",
    )
    .bind(installation.game_id)
    .bind(installation.download_id)
    .bind(&installation.path)
    .bind(&installation.executable)
    .bind(&installation.installer_kind)
    .bind(now_ms())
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

/// Forgets the installation of a game (the files are left untouched).
pub async fn delete_for_game(db: &Database, game_id: i64) -> CoreResult<bool> {
    let result = sqlx::query("DELETE FROM installations WHERE game_id = ?1")
        .bind(game_id)
        .execute(db.pool())
        .await?;
    Ok(result.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::games::{self, NewGame};

    async fn setup() -> (Database, i64) {
        let db = Database::in_memory().await.unwrap();
        let game = games::insert(
            &db,
            &NewGame {
                steam_appid: Some(1145360),
                title: "Hades".into(),
                ..NewGame::default()
            },
        )
        .await
        .unwrap();
        (db, game.id)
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
}
