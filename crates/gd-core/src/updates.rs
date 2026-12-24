//! Releases newer than the installed version of the games, found by the automatic search.

use std::cmp::Ordering;
use std::collections::HashMap;

use serde::Serialize;

use crate::db::Database;
use crate::error::CoreResult;
use crate::installations;
use crate::releases::{self, Release};
use crate::time::now_ms;
use crate::version::{GameVersion, Relation};

/// Time before a game is searched again.
pub const CHECK_AGAIN_MS: i64 = 7 * 24 * 3600 * 1000;
/// Games searched each day, at most.
pub const GAMES_PER_DAY: usize = 20;
const DAY_MS: i64 = 24 * 3600 * 1000;

/// A release that updates an installed game.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameUpdate {
    pub release: Release,
    pub version: Option<String>,
    pub build: Option<String>,
    /// Several results announce this version; otherwise its number may be wrong.
    pub confirmed: bool,
    /// The user left this version aside.
    pub ignored: bool,
    pub found_at: i64,
}

impl GameUpdate {
    pub fn game_version(&self) -> GameVersion {
        GameVersion::new(self.version.clone(), self.build.clone())
    }
}

/// An update to record.
#[derive(Debug, Clone, PartialEq)]
pub struct NewUpdate {
    pub release_id: i64,
    pub version: GameVersion,
    pub confirmed: bool,
}

#[derive(sqlx::FromRow)]
struct Row {
    release_id: i64,
    version: Option<String>,
    build: Option<String>,
    confirmed: bool,
    ignored: bool,
    found_at: i64,
}

impl Row {
    fn game_version(&self) -> GameVersion {
        GameVersion::new(self.version.clone(), self.build.clone())
    }
}

async fn rows(db: &Database, game_id: i64) -> CoreResult<Vec<Row>> {
    Ok(sqlx::query_as(
        "SELECT release_id, version, build, confirmed, ignored, found_at FROM game_updates \
         WHERE game_id = ?1",
    )
    .bind(game_id)
    .fetch_all(db.pool())
    .await?)
}

/// Updates of a game: the newest version first, and for each one the releases that only hold
/// the update first (they are smaller), then the most seeded ones.
pub async fn list(db: &Database, game_id: i64) -> CoreResult<Vec<GameUpdate>> {
    let mut found = Vec::new();
    for row in rows(db, game_id).await? {
        found.push(GameUpdate {
            release: releases::get(db, row.release_id).await?,
            version: row.version,
            build: row.build,
            confirmed: row.confirmed,
            ignored: row.ignored,
            found_at: row.found_at,
        });
    }
    found.sort_by(|a, b| {
        let versions = b.game_version().order(&a.game_version());
        versions
            .unwrap_or(Ordering::Equal)
            .then_with(|| b.release.is_partial().cmp(&a.release.is_partial()))
            .then_with(|| b.release.seeders.cmp(&a.release.seeders))
    });
    Ok(found)
}

/// Records the result of a search. The updates that were not found again are forgotten,
/// unless a site did not answer (`complete` is false) or the user ignored them: a version
/// ignored once stays ignored in its new releases.
pub async fn save(
    db: &Database,
    game_id: i64,
    updates: &[NewUpdate],
    complete: bool,
) -> CoreResult<()> {
    let known = rows(db, game_id).await?;
    let mut tx = db.pool().begin().await?;
    if complete {
        for row in known.iter().filter(|row| !row.ignored) {
            if !updates.iter().any(|new| new.release_id == row.release_id) {
                sqlx::query("DELETE FROM game_updates WHERE game_id = ?1 AND release_id = ?2")
                    .bind(game_id)
                    .bind(row.release_id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }
    for new in updates {
        let ignored = known
            .iter()
            .any(|row| row.ignored && row.game_version().relation(&new.version) == Relation::Same);
        sqlx::query(
            "INSERT INTO game_updates (game_id, release_id, version, build, confirmed, ignored, \
             found_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
             ON CONFLICT (game_id, release_id) DO UPDATE SET version = excluded.version, \
             build = excluded.build, confirmed = excluded.confirmed, ignored = excluded.ignored",
        )
        .bind(game_id)
        .bind(new.release_id)
        .bind(&new.version.version)
        .bind(&new.version.build)
        .bind(new.confirmed)
        .bind(ignored)
        .bind(now_ms())
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE games SET updates_checked_at = ?1 WHERE id = ?2")
        .bind(now_ms())
        .bind(game_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Leaves a version aside, or proposes it again.
pub async fn set_ignored(
    db: &Database,
    game_id: i64,
    version: &GameVersion,
    ignored: bool,
) -> CoreResult<()> {
    for row in rows(db, game_id).await? {
        if row.game_version().relation(version) == Relation::Same {
            sqlx::query(
                "UPDATE game_updates SET ignored = ?1 WHERE game_id = ?2 AND release_id = ?3",
            )
            .bind(ignored)
            .bind(game_id)
            .bind(row.release_id)
            .execute(db.pool())
            .await?;
        }
    }
    Ok(())
}

/// Forgets the updates that are not newer than the installed version any more.
pub async fn prune(db: &Database, game_id: i64) -> CoreResult<()> {
    let installed = installations::get_for_game(db, game_id)
        .await?
        .map(|installation| installation.game_version())
        .unwrap_or_default();
    for row in rows(db, game_id).await? {
        if installed.relation(&row.game_version()) != Relation::Newer {
            sqlx::query("DELETE FROM game_updates WHERE game_id = ?1 AND release_id = ?2")
                .bind(game_id)
                .bind(row.release_id)
                .execute(db.pool())
                .await?;
        }
    }
    Ok(())
}

/// Whether the updates of a game are searched, and when they were last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    pub watched: bool,
    pub checked_at: Option<i64>,
}

pub async fn watch(db: &Database, game_id: i64) -> CoreResult<Watch> {
    let watch = sqlx::query_as(
        "SELECT watch_updates AS watched, updates_checked_at AS checked_at FROM games \
         WHERE id = ?1",
    )
    .bind(game_id)
    .fetch_optional(db.pool())
    .await?;
    watch.ok_or_else(|| crate::CoreError::NotFound(format!("game #{game_id}")))
}

pub async fn set_watched(db: &Database, game_id: i64, watched: bool) -> CoreResult<()> {
    sqlx::query("UPDATE games SET watch_updates = ?1 WHERE id = ?2")
        .bind(watched)
        .bind(game_id)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// Records that a version was announced to the user. Returns `false` when it was already.
pub async fn announce(db: &Database, game_id: i64, version: &str) -> CoreResult<bool> {
    let result = sqlx::query(
        "UPDATE games SET update_notified = ?1 WHERE id = ?2 AND update_notified IS NOT ?1",
    )
    .bind(version)
    .bind(game_id)
    .execute(db.pool())
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Games whose updates can be searched: installed, on the disk, watched, with a version that
/// can be compared. The one searched the longest ago comes first.
pub async fn watched_games(db: &Database) -> CoreResult<Vec<(i64, Watch)>> {
    let installed: HashMap<i64, GameVersion> = installations::list(db)
        .await?
        .into_iter()
        .filter(|installation| !installation.missing)
        .map(|installation| (installation.game_id, installation.game_version()))
        .collect();
    let games: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT id, updates_checked_at FROM games WHERE watch_updates = 1 \
         ORDER BY updates_checked_at ASC NULLS FIRST, id ASC",
    )
    .fetch_all(db.pool())
    .await?;
    Ok(games
        .into_iter()
        .filter(|(id, _)| installed.get(id).is_some_and(GameVersion::is_comparable))
        .map(|(id, checked_at)| {
            let watched = true;
            (
                id,
                Watch {
                    watched,
                    checked_at,
                },
            )
        })
        .collect())
}

/// The games to search now: those not searched for a week, within the number allowed for a
/// day (counting the ones searched in the last 24 hours).
pub fn due(games: &[(i64, Watch)], now: i64) -> Vec<i64> {
    let since = |limit: i64| {
        move |watch: &Watch| {
            watch
                .checked_at
                .is_some_and(|checked| now - checked < limit)
        }
    };
    let (today, recently) = (since(DAY_MS), since(CHECK_AGAIN_MS));
    let done = games.iter().filter(|(_, watch)| today(watch)).count();
    games
        .iter()
        .filter(|(_, watch)| !recently(watch))
        .map(|(id, _)| *id)
        .take(GAMES_PER_DAY.saturating_sub(done))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installations::{NewInstallation, VersionSource};
    use crate::releases::NewRelease;
    use crate::test_support::{database_with_game, game};

    fn version(text: &str) -> GameVersion {
        GameVersion::new(Some(text.to_owned()), None)
    }

    /// An installed game in version 1.2, and releases of the versions given.
    async fn setup(releases: &[(&str, &str, i64)]) -> (Database, i64, Vec<NewUpdate>) {
        let (db, game_id) = database_with_game(&game(1_145_360, "Hades")).await;
        let installed = NewInstallation {
            game_id,
            path: r"D:\Jeux\Hades".into(),
            version: version("1.2"),
            version_source: Some(VersionSource::Release),
            ..NewInstallation::default()
        };
        installations::save(&db, &installed).await.unwrap();
        let new: Vec<NewRelease> = releases
            .iter()
            .enumerate()
            .map(|(index, (number, kind, seeders))| NewRelease {
                guid: format!("g{index}"),
                title: format!("Hades.v{number}-GRP{index}"),
                version: Some((*number).to_owned()),
                release_type: Some((*kind).to_owned()),
                seeders: Some(*seeders),
                ..NewRelease::default()
            })
            .collect();
        let saved = releases::save_search_results(&db, game_id, &new)
            .await
            .unwrap();
        let updates = saved
            .iter()
            .map(|release| NewUpdate {
                release_id: release.id,
                version: release.game_version(),
                confirmed: true,
            })
            .collect();
        (db, game_id, updates)
    }

    async fn titles(db: &Database, game_id: i64) -> Vec<String> {
        let updates = list(db, game_id).await.unwrap();
        updates.into_iter().map(|u| u.release.title).collect()
    }

    #[tokio::test]
    async fn the_newest_and_smallest_updates_come_first() {
        let (db, game_id, updates) = setup(&[
            ("1.3", "full", 500),
            ("1.4", "repack", 10),
            ("1.4", "update_only", 2),
            ("1.4", "full", 40),
        ])
        .await;
        assert_eq!(watch(&db, game_id).await.unwrap().checked_at, None);
        save(&db, game_id, &updates, true).await.unwrap();
        assert_eq!(
            titles(&db, game_id).await,
            [
                "Hades.v1.4-GRP2",
                "Hades.v1.4-GRP3",
                "Hades.v1.4-GRP1",
                "Hades.v1.3-GRP0"
            ]
        );
        assert!(watch(&db, game_id).await.unwrap().checked_at.is_some());
        // Not found again: forgotten only when every site answered.
        save(&db, game_id, &updates[..1], false).await.unwrap();
        assert_eq!(titles(&db, game_id).await.len(), 4);
        save(&db, game_id, &updates[..1], true).await.unwrap();
        assert_eq!(titles(&db, game_id).await, ["Hades.v1.3-GRP0"]);
    }

    #[tokio::test]
    async fn an_ignored_version_stays_ignored_in_its_new_releases() {
        let (db, game_id, updates) = setup(&[
            ("1.3", "full", 5),
            ("1.3.0", "repack", 9),
            ("1.4", "full", 1),
        ])
        .await;
        save(&db, game_id, &updates[..1], true).await.unwrap();
        set_ignored(&db, game_id, &version("1.3"), true)
            .await
            .unwrap();
        save(&db, game_id, &updates[1..], true).await.unwrap();
        let ignored: Vec<(Option<String>, bool)> = list(&db, game_id)
            .await
            .unwrap()
            .into_iter()
            .map(|update| (update.version, update.ignored))
            .collect();
        assert_eq!(
            ignored,
            [
                (Some("1.4".into()), false),
                (Some("1.3.0".into()), true),
                (Some("1.3".into()), true)
            ]
        );
        set_ignored(&db, game_id, &version("1.3"), false)
            .await
            .unwrap();
        assert!(list(&db, game_id).await.unwrap().iter().all(|u| !u.ignored));
    }

    #[tokio::test]
    async fn installed_versions_are_not_proposed_any_more() {
        let (db, game_id, updates) = setup(&[("1.3", "full", 5), ("1.4", "full", 1)]).await;
        save(&db, game_id, &updates, true).await.unwrap();
        prune(&db, game_id).await.unwrap();
        assert_eq!(titles(&db, game_id).await.len(), 2);
        installations::set_version(&db, game_id, &version("1.3"), VersionSource::User)
            .await
            .unwrap();
        prune(&db, game_id).await.unwrap();
        assert_eq!(titles(&db, game_id).await, ["Hades.v1.4-GRP1"]);
        // An unknown version compares with nothing.
        installations::set_version(&db, game_id, &GameVersion::default(), VersionSource::User)
            .await
            .unwrap();
        prune(&db, game_id).await.unwrap();
        assert!(titles(&db, game_id).await.is_empty());
    }

    #[tokio::test]
    async fn a_version_is_announced_once() {
        let (db, game_id, _) = setup(&[]).await;
        assert!(announce(&db, game_id, "1.3").await.unwrap());
        assert!(!announce(&db, game_id, "1.3").await.unwrap());
        assert!(announce(&db, game_id, "1.4").await.unwrap());
    }

    #[tokio::test]
    async fn only_the_comparable_games_that_are_watched_are_searched() {
        let (db, game_id, _) = setup(&[]).await;
        let watched = async || {
            let games = watched_games(&db).await.unwrap();
            games.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
        };
        assert_eq!(watched().await, [game_id]);
        set_watched(&db, game_id, false).await.unwrap();
        assert!(watched().await.is_empty());
        set_watched(&db, game_id, true).await.unwrap();
        installations::set_missing(&db, game_id, true)
            .await
            .unwrap();
        assert!(watched().await.is_empty());
        installations::set_missing(&db, game_id, false)
            .await
            .unwrap();
        installations::set_version(&db, game_id, &version("final"), VersionSource::User)
            .await
            .unwrap();
        assert!(watched().await.is_empty());
    }

    #[test]
    fn games_are_spread_over_the_week() {
        let now = 100 * DAY_MS;
        let at = |checked_at: Option<i64>| Watch {
            watched: true,
            checked_at,
        };
        let mut games = vec![
            (1, at(None)),
            (2, at(Some(now - 8 * DAY_MS))),
            (3, at(Some(now - 2 * DAY_MS))),
            (4, at(Some(now - DAY_MS / 2))),
        ];
        assert_eq!(due(&games, now), [1, 2]);
        games.extend((10..40).map(|id| (id, at(None))));
        // one was already searched today
        assert_eq!(due(&games, now).len(), GAMES_PER_DAY - 1);
        assert_eq!(due(&games, now + 30 * DAY_MS).len(), GAMES_PER_DAY);
    }
}
