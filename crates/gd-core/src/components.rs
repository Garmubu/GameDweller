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
    /// Name of the backup folder made before it, while it is kept.
    pub backup: Option<String>,
    /// Files it added to the game (paths in its folder).
    #[serde(skip)]
    #[sqlx(json)]
    pub files: Vec<String>,
}

impl Component {
    pub fn game_version(&self) -> GameVersion {
        GameVersion::new(self.version.clone(), self.build.clone())
    }

    /// A DLC that the user marked as installed: GameDweller did not install it.
    pub fn is_mark(&self) -> bool {
        self.kind == ComponentKind::Dlc
            && self.download_id.is_none()
            && self.backup.is_none()
            && self.files.is_empty()
    }
}

/// A content to record.
#[derive(Debug, Clone, Default)]
pub struct NewComponent {
    pub kind: ComponentKind,
    pub title: String,
    pub version: GameVersion,
    pub dlc_appid: Option<i64>,
    pub download_id: Option<i64>,
    /// Backup made before it: name of its folder, and [`Snapshot`] of the installation.
    pub backup: Option<(String, Snapshot)>,
}

/// The installation of a game and its contents before an update, to come back to them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub installation: SavedInstallation,
    pub contents: Vec<SavedComponent>,
}

/// What an update changes in an installation (the play time goes on).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
pub struct SavedInstallation {
    pub download_id: Option<i64>,
    pub executable: Option<String>,
    pub arguments: Option<String>,
    pub installer_kind: Option<String>,
    pub installed_at: i64,
    pub origin: String,
    pub version: Option<String>,
    pub build: Option<String>,
    pub version_source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
pub struct SavedComponent {
    pub kind: ComponentKind,
    pub title: String,
    pub version: Option<String>,
    pub build: Option<String>,
    pub dlc_appid: Option<i64>,
    pub download_id: Option<i64>,
    #[sqlx(json)]
    pub files: Vec<String>,
    pub installed_at: i64,
}

impl Snapshot {
    /// Version of the game before the update.
    pub fn game_version(&self) -> GameVersion {
        GameVersion::new(
            self.installation.version.clone(),
            self.installation.build.clone(),
        )
    }
}

const SELECT: &str = "SELECT c.id, c.kind, c.title, c.version, c.build, c.dlc_appid, \
     c.download_id, c.installed_at, c.backup, c.files FROM installed_components c \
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
    let (backup, previous) = match &component.backup {
        Some((name, snapshot)) => (Some(name), Some(serde_json::to_string(snapshot)?)),
        None => (None, None),
    };
    sqlx::query_scalar(
        "INSERT INTO installed_components (installation_id, kind, title, version, build, \
         dlc_appid, download_id, backup, previous, installed_at) \
         SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10 FROM installations WHERE game_id = ?1 \
         RETURNING id",
    )
    .bind(game_id)
    .bind(component.kind)
    .bind(&component.title)
    .bind(&component.version.version)
    .bind(&component.version.build)
    .bind(component.dlc_appid)
    .bind(component.download_id)
    .bind(backup)
    .bind(previous)
    .bind(now_ms())
    .fetch_optional(connection)
    .await?
    .ok_or_else(|| CoreError::NotFound(format!("installation of game #{game_id}")))
}

/// Marks a DLC of a game as installed (by another way than GameDweller), once.
pub async fn mark_dlc(db: &Database, game_id: i64, appid: i64, title: &str) -> CoreResult<()> {
    let known = list(db, game_id).await?;
    if known
        .iter()
        .any(|content| content.kind == ComponentKind::Dlc && content.dlc_appid == Some(appid))
    {
        return Ok(());
    }
    let mark = NewComponent {
        kind: ComponentKind::Dlc,
        title: title.to_owned(),
        dlc_appid: Some(appid),
        ..NewComponent::default()
    };
    add(db, game_id, &mark).await.map(|_| ())
}

/// Removes the mark of a DLC. A DLC that GameDweller installed stays.
pub async fn unmark_dlc(db: &Database, game_id: i64, appid: i64) -> CoreResult<()> {
    for content in list(db, game_id).await? {
        if content.is_mark() && content.dlc_appid == Some(appid) {
            sqlx::query("DELETE FROM installed_components WHERE id = ?1")
                .bind(content.id)
                .execute(db.pool())
                .await?;
        }
    }
    Ok(())
}

/// Records the files a content added to the game.
pub async fn set_files(db: &Database, id: i64, files: &[String]) -> CoreResult<()> {
    sqlx::query("UPDATE installed_components SET files = ?1 WHERE id = ?2")
        .bind(serde_json::to_string(files)?)
        .bind(id)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// Forgets the backups of a game (their folders are deleted), except the one of `kept`.
pub async fn clear_backups(db: &Database, game_id: i64, kept: Option<i64>) -> CoreResult<()> {
    sqlx::query(
        "UPDATE installed_components SET backup = NULL, previous = NULL \
         WHERE installation_id IN (SELECT id FROM installations WHERE game_id = ?1) \
         AND id IS NOT ?2",
    )
    .bind(game_id)
    .bind(kept)
    .execute(db.pool())
    .await?;
    Ok(())
}

/// The installation and its contents as they are now.
pub async fn snapshot(db: &Database, game_id: i64) -> CoreResult<Option<Snapshot>> {
    let installation = sqlx::query_as(
        "SELECT download_id, executable, arguments, installer_kind, installed_at, origin, \
         version, build, version_source FROM installations WHERE game_id = ?1",
    )
    .bind(game_id)
    .fetch_optional(db.pool())
    .await?;
    let Some(installation) = installation else {
        return Ok(None);
    };
    let contents = sqlx::query_as(
        "SELECT c.kind, c.title, c.version, c.build, c.dlc_appid, c.download_id, c.files, \
         c.installed_at FROM installed_components c \
         JOIN installations n ON n.id = c.installation_id WHERE n.game_id = ?1 ORDER BY c.id",
    )
    .bind(game_id)
    .fetch_all(db.pool())
    .await?;
    Ok(Some(Snapshot {
        installation,
        contents,
    }))
}

/// Snapshot recorded with the backup of a content.
pub async fn previous(db: &Database, id: i64) -> CoreResult<Option<Snapshot>> {
    let text: Option<Option<String>> =
        sqlx::query_scalar("SELECT previous FROM installed_components WHERE id = ?1")
            .bind(id)
            .fetch_optional(db.pool())
            .await?;
    text.flatten()
        .map(|text| serde_json::from_str(&text).map_err(Into::into))
        .transpose()
}

/// Puts the installation of a game and its contents back as they were. A download deleted
/// since is left out.
pub async fn restore(db: &Database, game_id: i64, snapshot: &Snapshot) -> CoreResult<()> {
    const KNOWN_DOWNLOAD: &str = "(SELECT id FROM downloads WHERE id = ?2)";
    let before = &snapshot.installation;
    let mut tx = db.pool().begin().await?;
    sqlx::query(&format!(
        "UPDATE installations SET download_id = {KNOWN_DOWNLOAD}, executable = ?3, \
         arguments = ?4, installer_kind = ?5, installed_at = ?6, origin = ?7, version = ?8, \
         build = ?9, version_source = ?10, missing = 0 WHERE game_id = ?1"
    ))
    .bind(game_id)
    .bind(before.download_id)
    .bind(&before.executable)
    .bind(&before.arguments)
    .bind(&before.installer_kind)
    .bind(before.installed_at)
    .bind(&before.origin)
    .bind(&before.version)
    .bind(&before.build)
    .bind(&before.version_source)
    .execute(&mut *tx)
    .await?;
    delete_all(&mut tx, game_id).await?;
    for content in &snapshot.contents {
        sqlx::query(&format!(
            "INSERT INTO installed_components (installation_id, download_id, kind, title, \
             version, build, dlc_appid, files, installed_at) \
             SELECT id, {KNOWN_DOWNLOAD}, ?3, ?4, ?5, ?6, ?7, ?8, ?9 FROM installations \
             WHERE game_id = ?1"
        ))
        .bind(game_id)
        .bind(content.download_id)
        .bind(content.kind)
        .bind(&content.title)
        .bind(&content.version)
        .bind(&content.build)
        .bind(content.dlc_appid)
        .bind(serde_json::to_string(&content.files)?)
        .bind(content.installed_at)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn delete_all(connection: &mut SqliteConnection, game_id: i64) -> CoreResult<()> {
    sqlx::query(
        "DELETE FROM installed_components WHERE installation_id = \
         (SELECT id FROM installations WHERE game_id = ?1)",
    )
    .bind(game_id)
    .execute(connection)
    .await?;
    Ok(())
}
