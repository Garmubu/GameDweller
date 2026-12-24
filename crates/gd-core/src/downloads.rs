//! Downloads followed by GameDweller.

use serde::Serialize;
use serde_json::Value;

use crate::db::Database;
use crate::error::{CoreError, CoreResult};
use crate::time::now_ms;

/// State of a download in GameDweller.
pub mod state {
    /// Added to the client, waiting for the file list.
    pub const PREPARING: &str = "preparing";
    pub const METADATA: &str = "metadata";
    pub const QUEUED: &str = "queued";
    pub const CHECKING: &str = "checking";
    pub const DOWNLOADING: &str = "downloading";
    pub const STALLED: &str = "stalled";
    pub const PAUSED: &str = "paused";
    pub const COMPLETED: &str = "completed";
    /// Kept stopped by GameDweller (every file was excluded).
    pub const BLOCKED: &str = "blocked";
    pub const ERROR: &str = "error";
    /// No longer present in the torrent client.
    pub const MISSING: &str = "missing";

    /// States in which the client is polled.
    pub const ACTIVE: [&str; 7] = [
        PREPARING,
        METADATA,
        QUEUED,
        CHECKING,
        DOWNLOADING,
        STALLED,
        PAUSED,
    ];
}

/// What the torrent client tells of a running download; `None` for what it does not tell.
#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Swarm {
    /// Bytes per second.
    pub upload_speed: Option<i64>,
    /// Uploaded / downloaded.
    pub ratio: Option<f64>,
    /// Connected peers that have the whole torrent, and the others.
    pub seeds: Option<i64>,
    pub peers: Option<i64>,
    /// The same ones, as announced by the trackers.
    pub swarm_seeds: Option<i64>,
    pub swarm_peers: Option<i64>,
}

/// A download, with the titles shown in the Downloads tab.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub id: i64,
    pub release_id: i64,
    pub release_title: String,
    /// `full`, `repack`, `update_only` or `dlc_only`.
    pub release_type: Option<String>,
    pub game_id: i64,
    pub game_title: String,
    pub game_cover: Option<String>,
    pub client_id: Option<i64>,
    pub client_hash: Option<String>,
    pub save_path: Option<String>,
    pub content_path: Option<String>,
    pub state: String,
    pub progress: f64,
    pub download_speed: i64,
    pub eta_seconds: Option<i64>,
    pub total_size: Option<i64>,
    pub excluded_files: Vec<String>,
    pub file_findings: Value,
    pub error: Option<String>,
    /// `probable` or `confirmed` for a password-protected archive.
    pub protection: Option<String>,
    /// Note giving the password (path inside the download).
    pub password_note: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub completed_at: Option<i64>,
    /// Name of the indexer the release comes from.
    pub indexer: Option<String>,
    /// The game of this download is installed.
    pub installed: bool,
    /// Given to the integrated client.
    pub integrated: bool,
    #[serde(flatten)]
    pub swarm: Swarm,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    release_id: i64,
    release_title: String,
    release_type: Option<String>,
    game_id: i64,
    game_title: String,
    game_images: String,
    client_id: Option<i64>,
    client_hash: Option<String>,
    save_path: Option<String>,
    content_path: Option<String>,
    state: String,
    progress: f64,
    download_speed: i64,
    eta_seconds: Option<i64>,
    total_size: Option<i64>,
    excluded_files: String,
    file_findings: String,
    error: Option<String>,
    protection: Option<String>,
    password_note: Option<String>,
    created_at: i64,
    updated_at: i64,
    completed_at: Option<i64>,
    indexer: Option<String>,
    installed: bool,
    integrated: bool,
    #[sqlx(flatten)]
    swarm: Swarm,
}

impl From<Row> for Download {
    fn from(row: Row) -> Self {
        let images: Value = serde_json::from_str(&row.game_images).unwrap_or(Value::Null);
        let cover = images
            .get("cover")
            .and_then(Value::as_str)
            .or_else(|| images.get("coverFallback").and_then(Value::as_str))
            .map(str::to_owned);
        Self {
            id: row.id,
            release_id: row.release_id,
            release_title: row.release_title,
            release_type: row.release_type,
            game_id: row.game_id,
            game_title: row.game_title,
            game_cover: cover,
            client_id: row.client_id,
            client_hash: row.client_hash,
            save_path: row.save_path,
            content_path: row.content_path,
            state: row.state,
            progress: row.progress,
            download_speed: row.download_speed,
            eta_seconds: row.eta_seconds,
            total_size: row.total_size,
            excluded_files: serde_json::from_str(&row.excluded_files).unwrap_or_default(),
            file_findings: serde_json::from_str(&row.file_findings).unwrap_or(Value::Array(vec![])),
            error: row.error,
            protection: row.protection,
            password_note: row.password_note,
            created_at: row.created_at,
            updated_at: row.updated_at,
            completed_at: row.completed_at,
            indexer: row.indexer,
            installed: row.installed,
            integrated: row.integrated,
            swarm: row.swarm,
        }
    }
}

const SELECT: &str = "SELECT d.id, d.release_id, r.title AS release_title, r.release_type, d.game_id, \
     g.title AS game_title, g.images AS game_images, d.client_id, d.client_hash, d.save_path, \
     d.content_path, d.state, d.progress, d.download_speed, d.eta_seconds, d.total_size, \
     d.excluded_files, d.file_findings, d.error, d.protection, d.password_note, d.created_at, \
     d.updated_at, d.completed_at, d.upload_speed, d.ratio, d.seeds, d.peers, d.swarm_seeds, \
     d.swarm_peers, \
     i.name AS indexer, \
     EXISTS (SELECT 1 FROM installations n WHERE n.game_id = d.game_id) AS installed, \
     COALESCE(c.kind = 'builtin', 0) AS integrated \
     FROM downloads d JOIN releases r ON r.id = d.release_id JOIN games g ON g.id = d.game_id \
     LEFT JOIN indexers i ON i.id = r.indexer_id \
     LEFT JOIN download_clients c ON c.id = d.client_id";

pub async fn insert(
    db: &Database,
    release_id: i64,
    game_id: i64,
    client_id: i64,
    client_hash: &str,
) -> CoreResult<Download> {
    let now = now_ms();
    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO downloads (release_id, game_id, client_id, client_hash, state, created_at, \
         updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6) RETURNING id",
    )
    .bind(release_id)
    .bind(game_id)
    .bind(client_id)
    .bind(client_hash.to_ascii_lowercase())
    .bind(state::PREPARING)
    .bind(now)
    .fetch_one(db.pool())
    .await?;
    get(db, id).await
}

pub async fn get(db: &Database, id: i64) -> CoreResult<Download> {
    let row: Option<Row> = sqlx::query_as(&format!("{SELECT} WHERE d.id = ?1"))
        .bind(id)
        .fetch_optional(db.pool())
        .await?;
    row.map(Download::from)
        .ok_or_else(|| CoreError::NotFound(format!("download #{id}")))
}

/// Every download, most recent first.
pub async fn list(db: &Database) -> CoreResult<Vec<Download>> {
    let rows: Vec<Row> = sqlx::query_as(&format!("{SELECT} ORDER BY d.id DESC"))
        .fetch_all(db.pool())
        .await?;
    Ok(rows.into_iter().map(Download::from).collect())
}

/// Downloads of a game, most recent first.
pub async fn list_for_game(db: &Database, game_id: i64) -> CoreResult<Vec<Download>> {
    let rows: Vec<Row> =
        sqlx::query_as(&format!("{SELECT} WHERE d.game_id = ?1 ORDER BY d.id DESC"))
            .bind(game_id)
            .fetch_all(db.pool())
            .await?;
    Ok(rows.into_iter().map(Download::from).collect())
}

/// Downloads whose progress must be followed.
pub async fn list_active(db: &Database) -> CoreResult<Vec<Download>> {
    Ok(list(db)
        .await?
        .into_iter()
        .filter(|download| state::ACTIVE.contains(&download.state.as_str()))
        .collect())
}

/// Progress reported by the torrent client.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress<'a> {
    pub state: &'a str,
    pub progress: f64,
    pub download_speed: i64,
    pub eta_seconds: Option<i64>,
    pub total_size: Option<i64>,
    pub save_path: Option<&'a str>,
    pub content_path: Option<&'a str>,
    pub swarm: Swarm,
}

/// Records the progress. A finished download is no longer followed: what changes while it
/// runs is not kept, rather than shown as it was at the end.
pub async fn update_progress(db: &Database, id: i64, progress: &Progress<'_>) -> CoreResult<()> {
    let finished = Swarm::default();
    let swarm = if progress.state == state::COMPLETED {
        &finished
    } else {
        &progress.swarm
    };
    sqlx::query(
        "UPDATE downloads SET state = ?1, progress = ?2, download_speed = ?3, eta_seconds = ?4, \
         total_size = COALESCE(?5, total_size), save_path = COALESCE(?6, save_path), \
         content_path = COALESCE(?7, content_path), updated_at = ?8, \
         completed_at = CASE WHEN ?1 = 'completed' AND completed_at IS NULL THEN ?8 ELSE completed_at END, \
         upload_speed = ?10, ratio = ?11, seeds = ?12, peers = ?13, swarm_seeds = ?14, \
         swarm_peers = ?15 WHERE id = ?9",
    )
    .bind(progress.state)
    .bind(progress.progress)
    .bind(progress.download_speed)
    .bind(progress.eta_seconds)
    .bind(progress.total_size)
    .bind(progress.save_path)
    .bind(progress.content_path)
    .bind(now_ms())
    .bind(id)
    .bind(swarm.upload_speed)
    .bind(swarm.ratio)
    .bind(swarm.seeds)
    .bind(swarm.peers)
    .bind(swarm.swarm_seeds)
    .bind(swarm.swarm_peers)
    .execute(db.pool())
    .await?;
    Ok(())
}

pub async fn set_state(
    db: &Database,
    id: i64,
    new_state: &str,
    error: Option<&str>,
) -> CoreResult<()> {
    sqlx::query(
        "UPDATE downloads SET state = ?1, error = ?2, download_speed = 0, upload_speed = NULL, \
         ratio = NULL, seeds = NULL, peers = NULL, swarm_seeds = NULL, swarm_peers = NULL, \
         updated_at = ?3 WHERE id = ?4",
    )
    .bind(new_state)
    .bind(error)
    .bind(now_ms())
    .bind(id)
    .execute(db.pool())
    .await?;
    Ok(())
}

/// Records the result of the file list rules.
pub async fn set_file_check(
    db: &Database,
    id: i64,
    excluded_files: &[String],
    findings: &Value,
) -> CoreResult<()> {
    sqlx::query("UPDATE downloads SET excluded_files = ?1, file_findings = ?2, updated_at = ?3 WHERE id = ?4")
        .bind(serde_json::to_string(excluded_files)?)
        .bind(findings.to_string())
        .bind(now_ms())
        .bind(id)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// Marks a download as a password-protected archive. A confirmed protection is never
/// lowered; `note` is the path of the note giving the password, when there is one.
pub async fn set_protection(
    db: &Database,
    id: i64,
    protection: crate::protected_releases::Protection,
    note: Option<&str>,
) -> CoreResult<()> {
    sqlx::query(
        "UPDATE downloads SET \
         protection = CASE WHEN protection = 'confirmed' THEN protection ELSE ?1 END, \
         password_note = COALESCE(?2, password_note), updated_at = ?3 WHERE id = ?4",
    )
    .bind(protection.as_str())
    .bind(note)
    .bind(now_ms())
    .bind(id)
    .execute(db.pool())
    .await?;
    Ok(())
}

pub async fn delete(db: &Database, id: i64) -> CoreResult<()> {
    let result = sqlx::query("DELETE FROM downloads WHERE id = ?1")
        .bind(id)
        .execute(db.pool())
        .await?;
    if result.rows_affected() == 0 {
        return Err(CoreError::NotFound(format!("download #{id}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{database_with_game, game, release_and_client};
    use serde_json::json;

    async fn setup() -> (Database, i64, i64, i64) {
        let mut new = game(1, "Game");
        new.images.cover = Some("https://cover".into());
        let (db, game_id) = database_with_game(&new).await;
        let (release_id, client_id) = release_and_client(&db, game_id, "Game-GRP").await;
        (db, game_id, release_id, client_id)
    }

    #[tokio::test]
    async fn lifecycle() {
        let (db, game_id, release_id, client_id) = setup().await;
        let download = insert(&db, release_id, game_id, client_id, "ABC")
            .await
            .unwrap();
        assert_eq!(download.state, state::PREPARING);
        assert_eq!(download.client_hash.as_deref(), Some("abc"));
        assert_eq!(download.game_title, "Game");
        assert_eq!(download.release_title, "Game-GRP");
        assert_eq!(download.game_cover.as_deref(), Some("https://cover"));
        assert_eq!(list_active(&db).await.unwrap().len(), 1);

        set_file_check(
            &db,
            download.id,
            &["Game/x.lnk".to_owned()],
            &json!([{ "code": "dangerous_extension" }]),
        )
        .await
        .unwrap();
        assert_eq!(download.swarm, Swarm::default());
        let swarm = Swarm {
            upload_speed: Some(700),
            ratio: Some(0.25),
            seeds: Some(3),
            peers: Some(0),
            swarm_seeds: Some(120),
            swarm_peers: None,
        };
        update_progress(
            &db,
            download.id,
            &Progress {
                state: state::DOWNLOADING,
                progress: 0.5,
                download_speed: 1000,
                eta_seconds: Some(60),
                total_size: Some(10),
                save_path: Some("D:\\dl"),
                content_path: None,
                swarm: swarm.clone(),
            },
        )
        .await
        .unwrap();
        let current = get(&db, download.id).await.unwrap();
        assert_eq!(current.progress, 0.5);
        assert_eq!(current.swarm, swarm);
        let shown = serde_json::to_value(&current).unwrap();
        assert_eq!(shown["swarmSeeds"], 120);
        assert_eq!(shown["swarmPeers"], Value::Null);
        assert_eq!(current.excluded_files, ["Game/x.lnk"]);
        assert_eq!(current.file_findings[0]["code"], "dangerous_extension");
        assert_eq!(current.completed_at, None);

        update_progress(
            &db,
            download.id,
            &Progress {
                state: state::COMPLETED,
                progress: 1.0,
                download_speed: 0,
                eta_seconds: None,
                total_size: None,
                save_path: None,
                content_path: Some("D:\\dl\\Game"),
                swarm,
            },
        )
        .await
        .unwrap();
        let done = get(&db, download.id).await.unwrap();
        // no longer followed: nothing is shown as it was at the end
        assert_eq!(done.swarm, Swarm::default());
        assert!(done.completed_at.is_some());
        assert_eq!(done.total_size, Some(10));
        assert_eq!(done.save_path.as_deref(), Some("D:\\dl"));
        assert!(list_active(&db).await.unwrap().is_empty());

        set_state(&db, download.id, state::ERROR, Some("boom"))
            .await
            .unwrap();
        assert_eq!(
            get(&db, download.id).await.unwrap().error.as_deref(),
            Some("boom")
        );
        assert_eq!(list_for_game(&db, game_id).await.unwrap().len(), 1);
        delete(&db, download.id).await.unwrap();
        assert!(list(&db).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn protection_is_never_lowered() {
        let (db, game_id, release_id, client_id) = setup().await;
        let download = insert(&db, release_id, game_id, client_id, "ABC")
            .await
            .unwrap();
        assert_eq!(download.protection, None);
        use crate::protected_releases::Protection;
        set_protection(
            &db,
            download.id,
            Protection::Probable,
            Some("Game/PASSWORD.txt"),
        )
        .await
        .unwrap();
        let probable = get(&db, download.id).await.unwrap();
        assert_eq!(probable.protection.as_deref(), Some("probable"));
        assert_eq!(probable.password_note.as_deref(), Some("Game/PASSWORD.txt"));
        set_protection(&db, download.id, Protection::Confirmed, None)
            .await
            .unwrap();
        set_protection(&db, download.id, Protection::Probable, None)
            .await
            .unwrap();
        let confirmed = get(&db, download.id).await.unwrap();
        assert_eq!(confirmed.protection.as_deref(), Some("confirmed"));
        assert_eq!(
            confirmed.password_note.as_deref(),
            Some("Game/PASSWORD.txt")
        );
    }
}
