//! What is installed for a game: the base game, then the updates and the DLC applied over
//! it, in order.

use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

use crate::db::Database;
use crate::error::{CoreError, CoreResult};
use crate::time::now_ms;
use crate::version::GameVersion;

/// Kind of an installed content.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum ComponentKind {
    /// The game itself.
    #[default]
    Base,
    Update,
    Dlc,
}

/// A content installed for a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    pub id: i64,
    pub kind: ComponentKind,
    /// Name of the release, or of the DLC the user marked as installed.
    pub title: String,
    pub version: Option<String>,
    pub build: Option<String>,
    pub dlc_appid: Option<i64>,
    /// Download it comes from, while it is kept.
    pub download_id: Option<i64>,
    pub installed_at: i64,
}

/// A content to record.
#[derive(Debug, Clone, Default)]
pub struct NewComponent {
    pub kind: ComponentKind,
    pub title: String,
    pub version: GameVersion,
    pub dlc_appid: Option<i64>,
    pub download_id: Option<i64>,
}

const SELECT: &str = "SELECT c.id, c.kind, c.title, c.version, c.build, c.dlc_appid, \
     c.download_id, c.installed_at FROM installed_components c \
     JOIN installations n ON n.id = c.installation_id";

/// Contents installed for a game, in the order they were applied.
pub async fn list(db: &Database, game_id: i64) -> CoreResult<Vec<Component>> {
    Ok(
        sqlx::query_as(&format!("{SELECT} WHERE n.game_id = ?1 ORDER BY c.id"))
            .bind(game_id)
            .fetch_all(db.pool())
            .await?,
    )
}

/// Records a content applied over the installation of a game.
pub async fn add(db: &Database, game_id: i64, component: &NewComponent) -> CoreResult<i64> {
    let mut connection = db.pool().acquire().await?;
    insert(&mut connection, game_id, component).await
}

pub(crate) async fn insert(
    connection: &mut SqliteConnection,
    game_id: i64,
    component: &NewComponent,
) -> CoreResult<i64> {
    sqlx::query_scalar(
        "INSERT INTO installed_components (installation_id, kind, title, version, build, \
         dlc_appid, download_id, installed_at) \
         SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8 FROM installations WHERE game_id = ?1 \
         RETURNING id",
    )
    .bind(game_id)
    .bind(component.kind)
    .bind(&component.title)
    .bind(&component.version.version)
    .bind(&component.version.build)
    .bind(component.dlc_appid)
    .bind(component.download_id)
    .bind(now_ms())
    .fetch_optional(connection)
    .await?
    .ok_or_else(|| CoreError::NotFound(format!("installation of game #{game_id}")))
}
