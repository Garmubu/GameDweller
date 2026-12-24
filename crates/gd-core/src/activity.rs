//! Chronological journal of everything the application does.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{QueryBuilder, Sqlite};

use crate::db::Database;
use crate::error::CoreResult;
use crate::time::now_ms;

/// Type of an activity event. The user interface translates each kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    AppStarted,
    GameAdded,
    GameRemoved,
    Search,
    ReleaseSent,
    DownloadCompleted,
    DownloadFailed,
    StaticAnalysis,
    SandboxTest,
    Installation,
    /// A game removed from the computer (its download is kept).
    Uninstallation,
    GameLaunched,
    /// A game added before its release came out.
    GameReleased,
    /// A newer version of an installed game was found.
    UpdateFound,
    /// Analysis of the games folder.
    LibraryScan,
    IndexerChanged,
    SettingsChanged,
    /// A download shared on another tracker, or no longer.
    CrossSeed,
    Error,
}

impl ActivityKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ActivityKind::AppStarted => "app_started",
            ActivityKind::GameAdded => "game_added",
            ActivityKind::GameRemoved => "game_removed",
            ActivityKind::Search => "search",
            ActivityKind::ReleaseSent => "release_sent",
            ActivityKind::DownloadCompleted => "download_completed",
            ActivityKind::DownloadFailed => "download_failed",
            ActivityKind::StaticAnalysis => "static_analysis",
            ActivityKind::SandboxTest => "sandbox_test",
            ActivityKind::Installation => "installation",
            ActivityKind::Uninstallation => "uninstallation",
            ActivityKind::GameLaunched => "game_launched",
            ActivityKind::GameReleased => "game_released",
            ActivityKind::UpdateFound => "update_found",
            ActivityKind::LibraryScan => "library_scan",
            ActivityKind::IndexerChanged => "indexer_changed",
            ActivityKind::SettingsChanged => "settings_changed",
            ActivityKind::CrossSeed => "cross_seed",
            ActivityKind::Error => "error",
        }
    }
}

/// Severity of an activity event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ActivityLevel {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

impl ActivityLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            ActivityLevel::Info => "info",
            ActivityLevel::Success => "success",
            ActivityLevel::Warning => "warning",
            ActivityLevel::Error => "error",
        }
    }
}

/// Event to record.
#[derive(Debug, Clone)]
pub struct NewActivity {
    pub kind: ActivityKind,
    pub level: ActivityLevel,
    pub game_id: Option<i64>,
    /// Fallback message (English), shown when no translation exists for the kind.
    pub message: String,
    /// Structured details, used by the interface to build a translated message.
    pub data: Value,
}

impl NewActivity {
    pub fn new(kind: ActivityKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            level: ActivityLevel::Info,
            game_id: None,
            message: message.into(),
            data: Value::Object(Default::default()),
        }
    }

    pub fn level(mut self, level: ActivityLevel) -> Self {
        self.level = level;
        self
    }

    pub fn game(mut self, game_id: i64) -> Self {
        self.game_id = Some(game_id);
        self
    }

    pub fn data(mut self, data: Value) -> Self {
        self.data = data;
        self
    }
}

/// Recorded event, as shown in the Activity tab.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityEvent {
    pub id: i64,
    pub timestamp: i64,
    pub kind: String,
    pub level: String,
    pub game_id: Option<i64>,
    pub game_title: Option<String>,
    pub message: String,
    pub data: Value,
}

#[derive(sqlx::FromRow)]
struct ActivityRow {
    id: i64,
    timestamp: i64,
    kind: String,
    level: String,
    game_id: Option<i64>,
    game_title: Option<String>,
    message: String,
    data: String,
}

impl From<ActivityRow> for ActivityEvent {
    fn from(row: ActivityRow) -> Self {
        Self {
            id: row.id,
            timestamp: row.timestamp,
            kind: row.kind,
            level: row.level,
            game_id: row.game_id,
            game_title: row.game_title,
            message: row.message,
            data: serde_json::from_str(&row.data).unwrap_or(Value::Null),
        }
    }
}

/// Filter for [`list`].
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ActivityFilter {
    /// Only these kinds (all kinds when empty).
    pub kinds: Vec<String>,
    /// Only events related to this game.
    pub game_id: Option<i64>,
    /// Only events strictly older than this identifier (pagination).
    pub before_id: Option<i64>,
    /// Maximum number of events (default 100, at most 500).
    pub limit: Option<u32>,
}

/// Records an event.
pub async fn record(db: &Database, event: NewActivity) -> CoreResult<i64> {
    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO activity (timestamp, kind, level, game_id, message, data) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) RETURNING id",
    )
    .bind(now_ms())
    .bind(event.kind.as_str())
    .bind(event.level.as_str())
    .bind(event.game_id)
    .bind(&event.message)
    .bind(event.data.to_string())
    .fetch_one(db.pool())
    .await?;
    Ok(id)
}

/// Records an event and never fails: errors are only logged. Use it for side journaling.
pub async fn record_quietly(db: &Database, event: NewActivity) {
    if let Err(error) = record(db, event).await {
        tracing::warn!(%error, "failed to record an activity event");
    }
}

/// Lists events, most recent first.
pub async fn list(db: &Database, filter: &ActivityFilter) -> CoreResult<Vec<ActivityEvent>> {
    let limit = i64::from(filter.limit.unwrap_or(100).clamp(1, 500));
    let mut query: QueryBuilder<'_, Sqlite> = QueryBuilder::new(
        "SELECT a.id, a.timestamp, a.kind, a.level, a.game_id, g.title AS game_title, \
         a.message, a.data FROM activity a LEFT JOIN games g ON g.id = a.game_id WHERE 1 = 1",
    );
    if let Some(game_id) = filter.game_id {
        query.push(" AND a.game_id = ").push_bind(game_id);
    }
    if let Some(before_id) = filter.before_id {
        query.push(" AND a.id < ").push_bind(before_id);
    }
    if !filter.kinds.is_empty() {
        query.push(" AND a.kind IN (");
        let mut separated = query.separated(", ");
        for kind in &filter.kinds {
            separated.push_bind(kind.clone());
        }
        separated.push_unseparated(")");
    }
    query.push(" ORDER BY a.id DESC LIMIT ").push_bind(limit);
    let rows = query
        .build_query_as::<ActivityRow>()
        .fetch_all(db.pool())
        .await?;
    Ok(rows.into_iter().map(ActivityEvent::from).collect())
}

/// Deletes the events of a game (a game removed from the computer leaves no history).
pub async fn delete_for_game(db: &Database, game_id: i64) -> CoreResult<u64> {
    let result = sqlx::query("DELETE FROM activity WHERE game_id = ?1")
        .bind(game_id)
        .execute(db.pool())
        .await?;
    Ok(result.rows_affected())
}

/// Deletes events older than the given timestamp. Returns the number of deleted events.
pub async fn prune_before(db: &Database, timestamp_ms: i64) -> CoreResult<u64> {
    let result = sqlx::query("DELETE FROM activity WHERE timestamp < ?1")
        .bind(timestamp_ms)
        .execute(db.pool())
        .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn record_and_list_most_recent_first() {
        let db = Database::in_memory().await.unwrap();
        record(&db, NewActivity::new(ActivityKind::AppStarted, "started"))
            .await
            .unwrap();
        record(
            &db,
            NewActivity::new(ActivityKind::Search, "search")
                .level(ActivityLevel::Success)
                .data(json!({ "query": "portal" })),
        )
        .await
        .unwrap();

        let events = list(&db, &ActivityFilter::default()).await.unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, "search");
        assert_eq!(events[0].level, "success");
        assert_eq!(events[0].data["query"], "portal");
        assert_eq!(events[1].kind, "app_started");
    }

    #[tokio::test]
    async fn filters_by_kind_and_paginates() {
        let db = Database::in_memory().await.unwrap();
        for i in 0..5 {
            let kind = if i % 2 == 0 {
                ActivityKind::Search
            } else {
                ActivityKind::Error
            };
            record(&db, NewActivity::new(kind, format!("event {i}")))
                .await
                .unwrap();
        }
        let searches = list(
            &db,
            &ActivityFilter {
                kinds: vec!["search".into()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(searches.len(), 3);

        let first_page = list(
            &db,
            &ActivityFilter {
                limit: Some(2),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(first_page.len(), 2);
        let second_page = list(
            &db,
            &ActivityFilter {
                limit: Some(2),
                before_id: Some(first_page[1].id),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(second_page.len(), 2);
        assert!(second_page[0].id < first_page[1].id);
    }

    #[tokio::test]
    async fn prune_removes_old_events() {
        let db = Database::in_memory().await.unwrap();
        record(&db, NewActivity::new(ActivityKind::AppStarted, "old"))
            .await
            .unwrap();
        let removed = prune_before(&db, now_ms() + 1_000).await.unwrap();
        assert_eq!(removed, 1);
    }

    #[tokio::test]
    async fn the_events_of_a_game_are_deleted() {
        let db = Database::in_memory().await.unwrap();
        let game = crate::games::insert(
            &db,
            &crate::games::NewGame {
                steam_appid: Some(1145360),
                title: "Hades".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        for kind in [ActivityKind::GameAdded, ActivityKind::Search] {
            record(&db, NewActivity::new(kind, "event").game(game.id))
                .await
                .unwrap();
        }
        record(&db, NewActivity::new(ActivityKind::AppStarted, "started"))
            .await
            .unwrap();
        assert_eq!(delete_for_game(&db, game.id).await.unwrap(), 2);
        let events = list(&db, &ActivityFilter::default()).await.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, "app_started");
    }
}
