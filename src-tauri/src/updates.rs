//! Search of the updates of the installed games: what counts as an update, the queue of the
//! games to search and the announcement of a new version. Nothing is ever downloaded: the
//! user chooses the release, which then follows the same steps as any other.

use std::collections::VecDeque;
use std::sync::Mutex;

use futures::future::join_all;
use gd_common::sync::lock;
use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::games;
use gd_core::indexers;
use gd_core::releases::{self, NewRelease};
use gd_core::updates::{self, NewUpdate};
use gd_core::version::{GameVersion, Relation};
use gd_indexers::LOW_RELEVANCE;
use gd_indexers::search;
use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::background;
use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::searching::{self, Subject};
use crate::state::AppState;

/// Games waiting for their search.
#[derive(Default)]
struct Queue {
    games: VecDeque<i64>,
    current: Option<i64>,
}

#[derive(Default)]
pub struct UpdateSearches {
    queue: Mutex<Queue>,
}

/// Progress of the searches, sent to the interface.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    /// Game being searched.
    pub current: Option<i64>,
    pub waiting: usize,
}

impl UpdateSearches {
    pub fn status(&self) -> UpdateStatus {
        let queue = lock(&self.queue);
        UpdateStatus {
            current: queue.current,
            waiting: queue.games.len(),
        }
    }
}

/// Result of the search of a game.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    /// Newest version found, that the user did not leave aside.
    pub version: Option<String>,
    /// Indexers that did not answer.
    pub unanswered: usize,
}

/// The installed game that the releases are compared with.
struct Installed {
    version: GameVersion,
    /// Languages of the installed release, when its name tells them.
    languages: Vec<String>,
}

fn is_multilingual(languages: &[String]) -> bool {
    languages
        .iter()
        .any(|language| language.starts_with("MULTI"))
}

impl Installed {
    /// Whether a release can be played like the installed one. A language that is not known on
    /// one side is no reason to leave the release.
    fn speaks(&self, languages: &[String]) -> bool {
        self.languages.is_empty()
            || languages.is_empty()
            || is_multilingual(&self.languages)
            || is_multilingual(languages)
            || languages.iter().any(|one| self.languages.contains(one))
    }

    /// Whether a release updates the game: named after it, strictly newer, and without a
    /// reason to avoid it.
    fn accepts(&self, release: &NewRelease) -> bool {
        let kind = release.release_type.as_deref();
        let risky = release.risk_flags.as_array().is_some_and(|flags| {
            flags
                .iter()
                .any(|flag| matches!(flag["severity"].as_str(), Some("high" | "critical")))
        });
        // An update made for another version than the installed one does not apply.
        let applies = kind != Some("update_only")
            || release.from_version().is_none_or(|from| {
                let from = GameVersion::new(Some(from), None);
                self.version.relation(&from) == Relation::Same
            });
        matches!(kind, Some("full" | "repack" | "update_only"))
            && !release.may_be_dlc()
            && applies
            && !risky
            && release
                .relevance
                .is_some_and(|score| score >= LOW_RELEVANCE)
            && release.seeders.is_some_and(|seeders| seeders > 0)
            && release.protection.is_none()
            && self.version.relation(&release.game_version()) == Relation::Newer
            && self.speaks(&release.languages)
    }
}

/// The results that update the game, with whether several results announce their version.
fn newer(installed: &Installed, results: Vec<NewRelease>) -> Vec<(NewRelease, bool)> {
    let versions: Vec<GameVersion> = results
        .iter()
        .filter(|release| {
            release
                .relevance
                .is_some_and(|score| score >= LOW_RELEVANCE)
        })
        .map(NewRelease::game_version)
        .collect();
    results
        .into_iter()
        .filter(|release| installed.accepts(release))
        .map(|release| {
            let version = release.game_version();
            let announced = versions
                .iter()
                .filter(|other| version.relation(other) == Relation::Same)
                .count();
            (release, announced > 1)
        })
        .collect()
}

/// Searches the updates of a game on every enabled indexer and records them.
pub async fn check_game(app: &AppHandle, game_id: i64) -> CommandResult<UpdateCheck> {
    let state = app.state::<AppState>();
    let game = games::get(&state.db, game_id).await?;
    let installation = crate::installation::installation_of(&state, game_id).await?;
    let version = installation.game_version();
    if !version.is_comparable() {
        return Err(CommandError::new(
            "update.no_version",
            "The installed version is not known: write it on the page of the game.",
        ));
    }
    let enabled = indexers::list_enabled(&state.db).await?;
    if enabled.is_empty() {
        return Err(CommandError::new(
            "search.no_indexers",
            "No indexer is enabled. Add one in the Indexers tab.",
        ));
    }
    let languages = match installation.download_id {
        Some(id) => match gd_core::downloads::get(&state.db, id).await {
            Ok(download) => releases::get(&state.db, download.release_id)
                .await
                .map(|release| release.languages)
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        },
        None => Vec::new(),
    };
    let installed = Installed { version, languages };

    let (targets, unavailable) = searching::targets(&state, &enabled).await;
    let queries = search::search_queries(&game.title);
    let answers = join_all(
        targets
            .iter()
            .map(|target| background::search_indexer(&state, target, &queries)),
    )
    .await;
    let unanswered = unavailable.len() + answers.iter().filter(|answer| answer.is_none()).count();
    if unanswered == enabled.len() {
        // Searched again the next day.
        return Err(CommandError::new(
            "update.no_answer",
            "No indexer answered: the updates could not be searched.",
        ));
    }
    let found = answers.into_iter().flatten().flatten().collect();
    let dlcs = searching::known_dlcs_of(&state, &game).await;
    let subject = Subject::read(&state, &game, dlcs).await?;
    let results = searching::analyse(&state, &subject, &enabled, found).await?;
    let (proposed, confirmed): (Vec<NewRelease>, Vec<bool>) =
        newer(&installed, results).into_iter().unzip();
    let saved = releases::save_search_results(&state.db, game_id, &proposed).await?;
    let new: Vec<NewUpdate> = saved
        .iter()
        .zip(confirmed)
        .map(|(release, confirmed)| NewUpdate {
            release_id: release.id,
            version: release.game_version(),
            confirmed,
        })
        .collect();
    updates::save(&state.db, game_id, &new, unanswered == 0).await?;

    let newest = updates::list(&state.db, game_id)
        .await?
        .into_iter()
        .find(|update| !update.ignored);
    let version = newest.and_then(|update| update.game_version().label());
    if let Some(version) = &version
        && updates::announce(&state.db, game_id, version).await?
    {
        tracing::info!(game_id, version, "update found");
        activity::record_quietly(
            &state.db,
            NewActivity::new(
                ActivityKind::UpdateFound,
                format!("Version {version} of {} found", game.title),
            )
            .game(game_id)
            .level(ActivityLevel::Info)
            .data(json!({ "title": game.title, "version": version })),
        )
        .await;
        let _ = app.emit(
            events::UPDATE_FOUND,
            json!({ "id": game_id, "title": game.title, "version": version }),
        );
    }
    let _ = app.emit(events::LIBRARY_CHANGED, game_id);
    Ok(UpdateCheck {
        version,
        unanswered,
    })
}

fn emit_status(app: &AppHandle) {
    let state = app.state::<AppState>();
    let _ = app.emit(events::UPDATES_CHANGED, state.updates.status());
}

/// Adds games to the queue, searched one after the other. Returns how many were added.
pub fn enqueue(app: &AppHandle, games: Vec<i64>) -> usize {
    let state = app.state::<AppState>();
    let (added, start) = {
        let mut queue = lock(&state.updates.queue);
        let idle = queue.current.is_none() && queue.games.is_empty();
        let new: Vec<i64> = games
            .into_iter()
            .filter(|game| queue.current != Some(*game) && !queue.games.contains(game))
            .collect();
        queue.games.extend(&new);
        (new.len(), idle && !new.is_empty())
    };
    if start {
        tauri::async_runtime::spawn(run_queue(app.clone()));
    }
    emit_status(app);
    added
}

async fn run_queue(app: AppHandle) {
    let state = app.state::<AppState>();
    loop {
        let next = {
            let mut queue = lock(&state.updates.queue);
            queue.current = queue.games.pop_front();
            queue.current
        };
        emit_status(&app);
        let Some(game_id) = next else {
            return;
        };
        if let Err(error) = check_game(&app, game_id).await {
            tracing::info!(game_id, code = %error.code, "updates not searched");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(version: &str, languages: &[&str]) -> Installed {
        Installed {
            version: GameVersion::new(Some(version.into()), None),
            languages: languages.iter().map(|l| (*l).to_owned()).collect(),
        }
    }

    /// A result as the analysis of the searches gives it.
    fn result(name: &str) -> NewRelease {
        let parsed = gd_indexers::parse_release_name(name);
        NewRelease {
            guid: name.into(),
            title: name.into(),
            seeders: Some(12),
            version: parsed.version.clone(),
            languages: parsed.languages.clone(),
            release_type: Some(parsed.release_type.as_str().into()),
            parsed: serde_json::to_value(&parsed).unwrap(),
            risk_flags: json!([]),
            relevance: Some(1.0),
            ..NewRelease::default()
        }
    }

    fn found(installed: &Installed, names: &[&str]) -> Vec<(String, bool)> {
        newer(installed, names.iter().map(|name| result(name)).collect())
            .into_iter()
            .map(|(release, confirmed)| (release.title, confirmed))
            .collect()
    }

    #[test]
    fn only_comparable_newer_versions_are_updates() {
        let game = installed("1.2", &[]);
        assert_eq!(
            found(
                &game,
                &[
                    "Hades.v1.3-GRP",
                    "Hades v1.3 [FitGirl Repack]",
                    "Hades.v1.2-GRP",
                    "Hades.v1.1-GRP",
                    "Hades.Build.17890045-GRP",
                    "Hades.v20231205-GRP",
                    "Hades-GRP",
                    "Hades.v1.9-ALONE",
                ]
            ),
            [
                ("Hades.v1.3-GRP".to_owned(), true),
                ("Hades v1.3 [FitGirl Repack]".to_owned(), true),
                // announced by one result only: to confirm
                ("Hades.v1.9-ALONE".to_owned(), false),
            ]
        );
    }

    #[test]
    fn an_update_must_start_from_the_installed_version() {
        let game = installed("1.2", &[]);
        let names = |names: &[&str]| -> Vec<String> {
            found(&game, names)
                .into_iter()
                .map(|found| found.0)
                .collect()
        };
        assert_eq!(
            names(&[
                "Hades.Update.v1.2.to.v1.3-GRP",
                "Hades.Update.v1.1.to.v1.3-GRP",
                "Hades.Update.v1.3-GRP",
                "Hades.DLC.v1.3-GRP",
            ]),
            ["Hades.Update.v1.2.to.v1.3-GRP", "Hades.Update.v1.3-GRP"]
        );
    }

    #[test]
    fn doubtful_releases_are_left() {
        let game = installed("1.2", &[]);
        let accepts = |change: fn(&mut NewRelease)| {
            let mut release = result("Hades.v1.3-GRP");
            change(&mut release);
            game.accepts(&release)
        };
        assert!(accepts(|_| {}));
        assert!(accepts(|r| r.risk_flags = json!([{ "severity": "medium" }])));
        assert!(!accepts(|r| r.risk_flags = json!([{ "severity": "high" }])));
        assert!(!accepts(|r| r.seeders = Some(0)));
        assert!(!accepts(|r| r.seeders = None));
        assert!(!accepts(|r| r.relevance = Some(0.45)));
        assert!(!accepts(|r| r.protection = Some("probable".into())));
        // maybe a DLC without the game
        assert!(!accepts(
            |r| r.parsed["dlc"] = json!({ "appid": 1, "content": "unsure" })
        ));
    }

    #[test]
    fn the_language_of_the_game_is_kept() {
        let names = [
            "Hades.v1.3.FRENCH-GRP",
            "Hades.v1.3.RUSSIAN-GRP",
            "Hades.v1.3-GRP",
        ];
        let kept = |languages: &[&str]| found(&installed("1.2", languages), &names).len();
        assert_eq!(kept(&["FR"]), 2);
        assert_eq!(kept(&["MULTI5"]), 3);
        assert_eq!(kept(&[]), 3);
        let game = installed("1.2", &["FR"]);
        assert_eq!(found(&game, &["Hades.v1.3.MULTi13.RUSSIAN-GRP"]).len(), 1);
    }
}
