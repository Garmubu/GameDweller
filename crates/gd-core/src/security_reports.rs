//! Security reports (static analysis and sandbox tests) attached to downloads.

use serde::Serialize;
use serde_json::Value;

use crate::db::Database;
use crate::error::{CoreError, CoreResult};
use crate::time::now_ms;

pub const KIND_STATIC: &str = "static";
pub const KIND_SANDBOX: &str = "sandbox";
pub const VERDICT_RUNNING: &str = "running";
pub const VERDICT_ERROR: &str = "error";
pub const VERDICT_INCOMPLETE: &str = "incomplete";

/// Whether a sandbox test verdict comes from a test that ran the game: only such a test
/// makes the game "tested".
pub fn is_complete_test(verdict: &str) -> bool {
    !matches!(
        verdict,
        VERDICT_RUNNING | VERDICT_ERROR | VERDICT_INCOMPLETE
    )
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityReport {
    pub id: i64,
    pub download_id: i64,
    pub game_id: i64,
    /// `static` or `sandbox`.
    pub kind: String,
    pub mode: Option<String>,
    /// `running`, `malicious`, `suspicious`, `nothing_detected`, `incomplete` or `error`.
    pub verdict: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub detections: Value,
    pub report: Value,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    download_id: i64,
    game_id: i64,
    kind: String,
    mode: Option<String>,
    verdict: String,
    started_at: i64,
    finished_at: Option<i64>,
    detections: String,
    report: String,
}

impl From<Row> for SecurityReport {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            download_id: row.download_id,
            game_id: row.game_id,
            kind: row.kind,
            mode: row.mode,
            verdict: row.verdict,
            started_at: row.started_at,
            finished_at: row.finished_at,
            detections: serde_json::from_str(&row.detections).unwrap_or(Value::Array(vec![])),
            report: serde_json::from_str(&row.report).unwrap_or(Value::Null),
        }
    }
}

const SELECT: &str = "SELECT s.id, s.download_id, d.game_id, s.kind, s.mode, s.verdict, \
     s.started_at, s.finished_at, s.detections, s.report FROM security_reports s \
     JOIN downloads d ON d.id = s.download_id";

/// Creates a report in the `running` state.
pub async fn start(
    db: &Database,
    download_id: i64,
    kind: &str,
    mode: Option<&str>,
) -> CoreResult<i64> {
    if kind != KIND_STATIC && kind != KIND_SANDBOX {
        return Err(CoreError::Invalid(format!("unknown report kind {kind}")));
    }
    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO security_reports (download_id, kind, mode, verdict, started_at) \
         VALUES (?1, ?2, ?3, 'running', ?4) RETURNING id",
    )
    .bind(download_id)
    .bind(kind)
    .bind(mode)
    .bind(now_ms())
    .fetch_one(db.pool())
    .await?;
    Ok(id)
}

/// Stores the outcome of a report.
pub async fn finish(
    db: &Database,
    id: i64,
    verdict: &str,
    detections: &Value,
    report: &Value,
) -> CoreResult<()> {
    let result = sqlx::query(
        "UPDATE security_reports SET verdict = ?1, detections = ?2, report = ?3, finished_at = ?4 \
         WHERE id = ?5",
    )
    .bind(verdict)
    .bind(detections.to_string())
    .bind(report.to_string())
    .bind(now_ms())
    .bind(id)
    .execute(db.pool())
    .await?;
    if result.rows_affected() == 0 {
        return Err(CoreError::NotFound(format!("security report #{id}")));
    }
    Ok(())
}

pub async fn get(db: &Database, id: i64) -> CoreResult<SecurityReport> {
    let row: Option<Row> = sqlx::query_as(&format!("{SELECT} WHERE s.id = ?1"))
        .bind(id)
        .fetch_optional(db.pool())
        .await?;
    row.map(SecurityReport::from)
        .ok_or_else(|| CoreError::NotFound(format!("security report #{id}")))
}

/// Reports of the downloads of a game, most recent first.
pub async fn list_for_game(db: &Database, game_id: i64) -> CoreResult<Vec<SecurityReport>> {
    let rows: Vec<Row> =
        sqlx::query_as(&format!("{SELECT} WHERE d.game_id = ?1 ORDER BY s.id DESC"))
            .bind(game_id)
            .fetch_all(db.pool())
            .await?;
    Ok(rows.into_iter().map(SecurityReport::from).collect())
}

/// Most recent report of a kind for a download.
pub async fn latest_for_download(
    db: &Database,
    download_id: i64,
    kind: &str,
) -> CoreResult<Option<SecurityReport>> {
    let row: Option<Row> = sqlx::query_as(&format!(
        "{SELECT} WHERE s.download_id = ?1 AND s.kind = ?2 ORDER BY s.id DESC LIMIT 1"
    ))
    .bind(download_id)
    .bind(kind)
    .fetch_optional(db.pool())
    .await?;
    Ok(row.map(SecurityReport::from))
}

/// Marks reports left `running` by a previous session as interrupted.
pub async fn fail_interrupted(db: &Database) -> CoreResult<u64> {
    let result = sqlx::query(
        "UPDATE security_reports SET verdict = 'error', finished_at = ?1, \
         report = json_object('interrupted', json('true')) WHERE verdict = 'running'",
    )
    .bind(now_ms())
    .execute(db.pool())
    .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download_clients;
    use crate::downloads;
    use crate::games::{self, NewGame};
    use crate::releases::{self, NewRelease};
    use serde_json::json;

    #[test]
    fn only_tests_that_ran_the_game_are_complete() {
        assert!(is_complete_test("nothing_detected"));
        assert!(is_complete_test("malicious"));
        assert!(!is_complete_test(VERDICT_INCOMPLETE));
        assert!(!is_complete_test(VERDICT_ERROR));
        assert!(!is_complete_test(VERDICT_RUNNING));
    }

    async fn setup() -> (Database, i64, i64) {
        let db = Database::in_memory().await.unwrap();
        let game = games::insert(
            &db,
            &NewGame {
                steam_appid: Some(1),
                title: "Game".into(),
                ..NewGame::default()
            },
        )
        .await
        .unwrap();
        let release = releases::save_search_results(
            &db,
            game.id,
            &[NewRelease {
                guid: "g".into(),
                title: "Game-GRP".into(),
                ..NewRelease::default()
            }],
        )
        .await
        .unwrap();
        let client = download_clients::save_default(
            &db,
            &download_clients::ClientInput {
                kind: "qbittorrent".into(),
                url: "http://localhost:8080".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let download = downloads::insert(&db, release[0].id, game.id, client.id, "abc")
            .await
            .unwrap();
        (db, game.id, download.id)
    }

    #[tokio::test]
    async fn lifecycle() {
        let (db, game_id, download_id) = setup().await;
        assert!(start(&db, download_id, "other", None).await.is_err());
        let id = start(&db, download_id, KIND_STATIC, None).await.unwrap();
        let running = get(&db, id).await.unwrap();
        assert_eq!(running.verdict, VERDICT_RUNNING);
        assert_eq!(running.game_id, game_id);

        finish(
            &db,
            id,
            "suspicious",
            &json!([{ "rule": "packed_executable" }]),
            &json!({ "filesScanned": 3 }),
        )
        .await
        .unwrap();
        let done = get(&db, id).await.unwrap();
        assert_eq!(done.verdict, "suspicious");
        assert!(done.finished_at.is_some());
        assert_eq!(done.detections[0]["rule"], "packed_executable");
        assert_eq!(done.report["filesScanned"], 3);

        let second = start(&db, download_id, KIND_SANDBOX, Some("sandboxie"))
            .await
            .unwrap();
        assert_eq!(list_for_game(&db, game_id).await.unwrap().len(), 2);
        assert_eq!(
            latest_for_download(&db, download_id, KIND_SANDBOX)
                .await
                .unwrap()
                .map(|r| r.id),
            Some(second)
        );
        assert_eq!(fail_interrupted(&db).await.unwrap(), 1);
        assert_eq!(get(&db, second).await.unwrap().verdict, "error");
    }

    #[tokio::test]
    async fn incomplete_tests_are_stored() {
        let (db, _, download_id) = setup().await;
        let id = start(&db, download_id, KIND_SANDBOX, Some("sandboxie"))
            .await
            .unwrap();
        finish(&db, id, VERDICT_INCOMPLETE, &json!([]), &json!({}))
            .await
            .unwrap();
        let report = get(&db, id).await.unwrap();
        assert_eq!(report.verdict, VERDICT_INCOMPLETE);
        assert!(!is_complete_test(&report.verdict));
        // Any other verdict is still refused by the database.
        let other = start(&db, download_id, KIND_SANDBOX, None).await.unwrap();
        assert!(
            finish(&db, other, "safe", &json!([]), &json!({}))
                .await
                .is_err()
        );
    }
}
