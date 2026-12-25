//! Analysis of the games folder, on the model of cinearr's library scan: the folder is read
//! at each launch and on demand, so that games copied or removed by hand are taken into
//! account. Each direct subfolder is a game, recognised from its name on the Steam Store
//! (and IGDB when configured). Nothing found on disk is ever started.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use gd_common::sync::lock;
use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::games::{self, GameStatus};
use gd_core::installations::{self, NewInstallation, VersionSource};
use gd_core::time::now_ms;
use gd_core::version::GameVersion;
use gd_indexers::release_name::parse_release_name;
use gd_metadata::{GameSource, GameSummary, MetadataLanguage, SexualContent};
use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::state::AppState;

/// An analysis stops after this time.
const SCAN_LIMIT: Duration = Duration::from_secs(30 * 60);

/// A subfolder that could not be recognised.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnknownFolder {
    pub name: String,
    pub path: String,
}

/// An error of the analysis, translated by the interface from its code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanError {
    /// Folder concerned, if any.
    pub folder: Option<String>,
    pub code: String,
    pub message: String,
    pub detail: Option<String>,
}

impl ScanError {
    fn new(folder: Option<String>, error: CommandError) -> Self {
        Self {
            folder,
            code: error.code,
            message: error.message,
            detail: error.detail,
        }
    }
}

/// Summary of the running or last analysis.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub running: bool,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// Folder analysed.
    pub folder: Option<String>,
    /// Games found in the folder and added to the library.
    pub added: Vec<String>,
    /// Folders of the library found on disk.
    pub linked: usize,
    /// Games of the library whose folder disappeared.
    pub missing: Vec<String>,
    /// Folders that could not be recognised.
    pub unknown: Vec<UnknownFolder>,
    pub errors: Vec<ScanError>,
}

impl ScanReport {
    fn changed(&self) -> bool {
        !self.added.is_empty() || !self.missing.is_empty()
    }
}

/// The running or last analysis.
#[derive(Default)]
pub struct Scanner {
    report: Mutex<ScanReport>,
}

impl Scanner {
    pub fn report(&self) -> ScanReport {
        lock(&self.report).clone()
    }

    /// Removes a folder from the unrecognised list (it was associated with a game).
    pub fn forget_unknown(&self, path: &str) {
        lock(&self.report)
            .unknown
            .retain(|folder| folder.path != path);
    }
}

/// Starts an analysis in the background unless one is running.
pub fn start(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    {
        let mut report = lock(&state.scanner.report);
        if report.running {
            return false;
        }
        *report = ScanReport {
            running: true,
            started_at: Some(now_ms()),
            ..ScanReport::default()
        };
    }
    let _ = app.emit(events::SCAN_CHANGED, state.scanner.report());
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<AppState>();
        let mut report = match tokio::time::timeout(SCAN_LIMIT, scan(&handle)).await {
            Ok(Ok(report)) => report,
            Ok(Err(error)) => ScanReport {
                errors: vec![ScanError::new(None, error)],
                ..ScanReport::default()
            },
            Err(_) => ScanReport {
                errors: vec![ScanError::new(
                    None,
                    CommandError::new(
                        "library.scan_timeout",
                        "The analysis of the games folder took too long.",
                    ),
                )],
                ..ScanReport::default()
            },
        };
        report.running = false;
        report.started_at = state.scanner.report().started_at;
        report.finished_at = Some(now_ms());
        if report.changed() {
            activity::record_quietly(
                &state.db,
                NewActivity::new(
                    ActivityKind::LibraryScan,
                    format!(
                        "Games folder analysis: {} added, {} found, {} missing, {} not recognised",
                        report.added.len(),
                        report.linked,
                        report.missing.len(),
                        report.unknown.len()
                    ),
                )
                .level(ActivityLevel::Info)
                .data(json!({
                    "added": report.added.len(),
                    "linked": report.linked,
                    "missing": report.missing.len(),
                    "unknown": report.unknown.len(),
                })),
            )
            .await;
            let _ = handle.emit(events::LIBRARY_CHANGED, ());
        }
        *lock(&state.scanner.report) = report.clone();
        let _ = handle.emit(events::SCAN_CHANGED, report);
    });
    true
}

/// Title and year read from a folder name (`Hades (2020)`, `Hades.v1.38-GOG`,
/// `Hades [FitGirl Repack]`).
pub fn folder_query(name: &str) -> (String, Option<i32>) {
    let year = name
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| part.len() == 4)
        .filter_map(|part| part.parse::<i32>().ok())
        .find(|year| (1970..=2100).contains(year));
    let parsed = parse_release_name(name);
    let mut words: Vec<&str> = parsed.title.split_whitespace().collect();
    if let Some(year) = year {
        let text = year.to_string();
        if words.len() > 1 && words.last() == Some(&text.as_str()) {
            words.pop();
        }
    }
    (words.join(" "), year)
}

fn comparable(title: &str) -> Vec<char> {
    gd_metadata::text::comparable_title(title)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// Edit distance between two strings (small strings: titles).
fn distance(a: &[char], b: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(ca != cb);
            current.push(substitution.min(previous[j + 1] + 1).min(current[j] + 1));
        }
        previous = current;
    }
    previous[b.len()]
}

/// The search result that matches a folder: same title (or nearly: one wrong character in
/// ten), and the same year when both are known.
pub fn pick_match<'a>(
    title: &str,
    year: Option<i32>,
    candidates: &'a [GameSummary],
) -> Option<&'a GameSummary> {
    let wanted = comparable(title);
    if wanted.len() < 2 {
        return None;
    }
    let tolerance = wanted.len() / 10;
    candidates
        .iter()
        .filter(|candidate| {
            let candidate_year = candidate
                .release_date
                .as_deref()
                .and_then(|date| date.get(..4))
                .and_then(|text| text.parse::<i32>().ok());
            match (year, candidate_year) {
                (Some(a), Some(b)) => (a - b).abs() <= 1,
                _ => true,
            }
        })
        .map(|candidate| (distance(&wanted, &comparable(&candidate.title)), candidate))
        .filter(|(distance, _)| *distance <= tolerance)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

/// Whether a missing folder is really gone: its parent folder can be read. A folder on a
/// disk that is not plugged in is left alone.
fn reachable(path: &Path) -> bool {
    path.parent().is_some_and(Path::is_dir)
}

fn path_key(path: &Path) -> String {
    path.display()
        .to_string()
        .trim_end_matches(['\\', '/'])
        .to_lowercase()
}

async fn scan(app: &AppHandle) -> CommandResult<ScanReport> {
    let state = app.state::<AppState>();
    let root = state.library_dir().await?;
    let language = state.metadata_language().await;
    let mut report = ScanReport {
        folder: Some(root.display().to_string()),
        ..ScanReport::default()
    };

    // Folders of the library.
    let installed = installations::list(&state.db).await?;
    let mut known: HashSet<String> = HashSet::new();
    for installation in &installed {
        let path = PathBuf::from(&installation.path);
        known.insert(path_key(&path));
        if path.is_dir() {
            report.linked += 1;
            if installation.missing {
                installations::set_missing(&state.db, installation.game_id, false).await?;
            }
        } else if reachable(&path) && !installation.missing {
            installations::set_missing(&state.db, installation.game_id, true).await?;
            let title = games::get(&state.db, installation.game_id)
                .await
                .map(|game| game.title)
                .unwrap_or_else(|_| installation.path.clone());
            report.missing.push(title);
        }
    }

    // New folders.
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Ok(report);
    };
    let mut folders: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            // Hidden folders and the working folder of the installations.
            !name.starts_with('.') && !name.starts_with('_')
        })
        .filter(|path| !known.contains(&path_key(path)))
        .collect();
    folders.sort();
    for folder in folders {
        let name = folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        match identify(&state, &name, language).await {
            Ok(Some((source, id))) => {
                match link_folder(&state, &folder, source, id, language).await {
                    Ok(title) => report.added.push(title),
                    Err(error) => {
                        tracing::warn!(folder = %folder.display(), code = %error.code, "cannot add a game found on disk");
                        report.unknown.push(UnknownFolder {
                            name,
                            path: folder.display().to_string(),
                        });
                    }
                }
            }
            Ok(None) => report.unknown.push(UnknownFolder {
                name,
                path: folder.display().to_string(),
            }),
            Err(error) => {
                report
                    .errors
                    .push(ScanError::new(Some(name.clone()), error));
                report.unknown.push(UnknownFolder {
                    name,
                    path: folder.display().to_string(),
                });
            }
        }
    }
    report
        .unknown
        .sort_by_key(|folder| folder.name.to_lowercase());
    Ok(report)
}

/// The game a folder name stands for.
async fn identify(
    state: &AppState,
    name: &str,
    language: MetadataLanguage,
) -> CommandResult<Option<(GameSource, i64)>> {
    let (title, year) = folder_query(name);
    if title.chars().count() < 2 {
        return Ok(None);
    }
    // The game is already on the disk: its content does not matter here.
    let results = state
        .metadata
        .search(&title, language, SexualContent::Shown)
        .await?;
    Ok(pick_match(&title, year, &results.items).map(|item| (item.source, item.source_id)))
}

/// Adds the game of a folder to the library (or links it to the game already there), with
/// its main executable when it is clear. Returns the title of the game.
pub async fn link_folder(
    state: &AppState,
    folder: &Path,
    source: GameSource,
    id: i64,
    language: MetadataLanguage,
) -> CommandResult<String> {
    let mut details = state.metadata.details(source, id, language).await?;
    if !details.is_game {
        return Err(CommandError::new(
            "library.not_a_game",
            "This product is not a game: it cannot be added to the library.",
        ));
    }
    let game = match details.library_id {
        Some(game_id) => games::get(&state.db, game_id).await?,
        None => {
            // On disk: released, whatever the store says.
            details.coming_soon = false;
            games::insert(&state.db, &details.to_new_game()).await?
        }
    };
    if let Some(existing) = installations::get_for_game(&state.db, game.id).await?
        && Path::new(&existing.path).is_dir()
        && path_key(Path::new(&existing.path)) != path_key(folder)
    {
        return Err(CommandError::new(
            "library.already_installed",
            format!("{} is already installed in {}", game.title, existing.path),
        )
        .with_detail(Some(existing.path)));
    }
    let root = folder.to_path_buf();
    let title = game.title.clone();
    let (selection, version) = tauri::async_runtime::spawn_blocking(move || {
        (
            gd_install::find_executables(&root, &title),
            gd_install::gog::installed_version(&root),
        )
    })
    .await
    .unwrap_or_default();
    let program = selection.chosen();
    installations::save(
        &state.db,
        &NewInstallation {
            game_id: game.id,
            path: folder.display().to_string(),
            executable: program.map(|exe| exe.relative.clone()),
            arguments: program.and_then(|exe| exe.arguments.clone()),
            title: folder
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            version: GameVersion::new(version, None),
            version_source: Some(VersionSource::Gog),
            found_by_scan: true,
            ..NewInstallation::default()
        },
    )
    .await?;
    gd_core::updates::prune(&state.db, game.id).await?;
    games::set_status(&state.db, game.id, GameStatus::Installed, None).await?;
    games::set_release_state(&state.db, game.id, None).await?;
    Ok(game.title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(title: &str, date: Option<&str>) -> GameSummary {
        GameSummary {
            source: GameSource::Steam,
            source_id: 1,
            title: title.into(),
            cover: None,
            cover_fallback: None,
            landscape: None,
            release_date: date.map(str::to_owned),
            library_id: None,
        }
    }

    #[test]
    fn folder_names_give_a_title_and_a_year() {
        assert_eq!(folder_query("Hades (2020)"), ("Hades".into(), Some(2020)));
        assert_eq!(folder_query("Hades"), ("Hades".into(), None));
        let (title, _) = folder_query("Hades.v1.38-GOG");
        assert_eq!(title, "Hades");
        let (title, _) = folder_query("Hollow Knight [FitGirl Repack]");
        assert_eq!(title, "Hollow Knight");
        let (title, year) = folder_query("2077");
        assert_eq!((title.as_str(), year), ("2077", Some(2077)));
    }

    #[test]
    fn only_close_titles_match() {
        let candidates = [
            summary("Hades II", None),
            summary("Hades", Some("2020-09-17")),
            summary("Hades Original Soundtrack", None),
        ];
        assert_eq!(
            pick_match("Hades", None, &candidates).map(|c| c.title.as_str()),
            Some("Hades")
        );
        assert_eq!(
            pick_match("Hades", Some(2020), &candidates).map(|c| c.title.as_str()),
            Some("Hades")
        );
        // Wrong year: no match.
        assert_eq!(pick_match("Hades", Some(2015), &candidates), None);
        assert_eq!(
            pick_match(
                "The Witcher 3 Wild Hunt",
                None,
                &[summary("The Witcher® 3: Wild Hunt", None)]
            )
            .map(|c| c.title.as_str()),
            Some("The Witcher® 3: Wild Hunt")
        );
        assert_eq!(
            pick_match("Portal", None, &[summary("Portal 2", None)]),
            None
        );
        assert_eq!(pick_match("x", None, &candidates), None);
    }

    #[test]
    fn edit_distance() {
        let chars = |s: &str| s.chars().collect::<Vec<_>>();
        assert_eq!(distance(&chars("kitten"), &chars("sitting")), 3);
        assert_eq!(distance(&chars(""), &chars("abc")), 3);
        assert_eq!(distance(&chars("same"), &chars("same")), 0);
    }
}
