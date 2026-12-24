//! Detection of the main executable of an installed game.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use gd_common::text::compact;
use serde::Serialize;

use crate::emulator;
use crate::fsops::list_tree;

/// An executable that may start the game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExeCandidate {
    pub path: PathBuf,
    /// Path relative to the installation folder.
    pub relative: String,
    pub size: u64,
    pub has_icon: Option<bool>,
    pub score: i32,
    /// Arguments that start the game, for the emulator of an old game.
    pub arguments: Option<String>,
}

/// Ranked executables of an installation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExeSelection {
    pub candidates: Vec<ExeCandidate>,
    /// The best candidates are too close: the user should choose.
    pub ambiguous: bool,
}

impl ExeSelection {
    pub fn best(&self) -> Option<&ExeCandidate> {
        self.candidates.first()
    }

    /// The program that starts the game, when the user has nothing to choose.
    pub fn chosen(&self) -> Option<&ExeCandidate> {
        self.best().filter(|_| !self.ambiguous)
    }
}

/// File name parts of programs that never start the game.
const EXCLUDED_NAME_PARTS: [&str; 27] = [
    "crash",
    "redist",
    "vcredist",
    "vc_redist",
    "dxsetup",
    "dxwebsetup",
    "directx",
    "dotnet",
    "ndp4",
    "physx",
    "oalinst",
    "prereq",
    "easyanticheat",
    "battleye",
    "beservice",
    "uninstall",
    "unitycrashhandler",
    "browsersubprocess",
    "notification_helper",
    "quicksfv",
    "unarc",
    "crashpad",
    // NW.js and Electron
    "nwjc",
    "chromedriver",
    "elevate",
    // Godot: the same game with a console
    ".console",
    // settings of DOSBox in the GOG games
    "dosconfig",
];

/// File name prefixes of programs that never start the game.
const EXCLUDED_NAME_PREFIXES: [&str; 4] = ["unins", "setup", "update", "install"];

/// Folder name parts holding only redistributables or installers.
const EXCLUDED_FOLDER_PARTS: [&str; 7] = [
    "redist",
    "directx",
    "prereq",
    "__installer",
    "dotnet",
    "easyanticheat",
    "battleye",
];

/// Folders that usually hold the game program.
const BINARY_FOLDERS: [&str; 8] = [
    "bin", "bin64", "binaries", "x64", "win64", "win32", "game", "x86_64",
];

/// Suffixes added to program names by engines (`Game-Win64-Shipping.exe`).
const ENGINE_SUFFIXES: [&str; 8] = [
    "win64shipping",
    "shipping",
    "win64",
    "x64",
    "dx11",
    "dx12",
    "vulkan",
    "64",
];

/// Words ignored when comparing a title with a file name.
const STOP_WORDS: [&str; 8] = [
    "the",
    "of",
    "a",
    "an",
    "and",
    "edition",
    "remastered",
    "game",
];

/// Largest executable read to look into its resources.
const MAX_ICON_SCAN: u64 = 128 * 1024 * 1024;

/// Number of candidates whose icon is checked.
const ICON_CHECKS: usize = 12;

/// Offset, in a program, of the position of its Windows header.
const WINDOWS_HEADER: u64 = 0x3C;

/// Whether a program only runs on DOS: it has no Windows part, or one of 16 bits. Windows
/// cannot start it.
pub fn is_dos_program(path: &Path) -> bool {
    let read = || -> std::io::Result<bool> {
        let mut file = File::open(path)?;
        let mut start = [0u8; WINDOWS_HEADER as usize + 4];
        file.read_exact(&mut start)?;
        if !start.starts_with(b"MZ") {
            return Ok(false);
        }
        let position = start[WINDOWS_HEADER as usize..]
            .try_into()
            .map(u32::from_le_bytes);
        let mut signature = [0u8; 4];
        let is_read = position.is_ok_and(|position| {
            file.seek(SeekFrom::Start(position.into())).is_ok()
                && file.read_exact(&mut signature).is_ok()
        });
        Ok(!is_read || signature != *b"PE\0\0")
    };
    read().unwrap_or(false)
}

/// Whether an executable is a known helper (uninstaller, redistributable, crash
/// reporter…).
pub fn is_excluded(relative: &Path) -> bool {
    let name = relative
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if EXCLUDED_NAME_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || EXCLUDED_NAME_PARTS.iter().any(|part| name.contains(part))
    {
        return true;
    }
    relative.parent().is_some_and(|parent| {
        parent.components().any(|component| match component {
            Component::Normal(folder) => {
                let folder = folder.to_string_lossy().to_lowercase();
                EXCLUDED_FOLDER_PARTS
                    .iter()
                    .any(|part| folder.contains(part))
            }
            _ => false,
        })
    })
}

fn title_words(title: &str) -> Vec<String> {
    title
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| !word.is_empty() && !STOP_WORDS.contains(&word.as_str()))
        .collect()
}

fn strip_engine_suffixes(stem: &str) -> String {
    let mut stem = compact(stem);
    loop {
        let Some(suffix) = ENGINE_SUFFIXES
            .iter()
            .find(|suffix| stem.len() > suffix.len() + 2 && stem.ends_with(*suffix))
        else {
            return stem;
        };
        stem.truncate(stem.len() - suffix.len());
    }
}

/// Similarity between the title of the game and a program name, from 0 to 60.
pub fn title_score(title: &str, stem: &str) -> i32 {
    let name = strip_engine_suffixes(stem);
    if name.is_empty() {
        return 0;
    }
    let words = title_words(title);
    let joined: String = words.concat();
    if joined.is_empty() {
        return 0;
    }
    if name == joined || name == compact(title) {
        return 60;
    }
    if joined.len() >= 3 && name.len() >= 3 && (name.contains(&joined) || joined.contains(&name)) {
        return 45;
    }
    let acronym: String = words
        .iter()
        .filter_map(|word| word.chars().next())
        .collect();
    if acronym.len() >= 2 && (name == acronym || name.starts_with(&acronym)) {
        return 35;
    }
    let matching = words
        .iter()
        .filter(|word| word.len() >= 3 && name.contains(word.as_str()))
        .count();
    (30 * matching / words.len()) as i32
}

fn location_score(relative: &Path) -> i32 {
    let folders: Vec<String> = relative
        .parent()
        .map(|parent| {
            parent
                .components()
                .filter_map(|component| match component {
                    Component::Normal(folder) => Some(folder.to_string_lossy().to_lowercase()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    if folders.is_empty() {
        return 25;
    }
    let binary = folders
        .iter()
        .any(|folder| BINARY_FOLDERS.contains(&folder.as_str()));
    let depth_penalty = 8 * folders.len() as i32;
    if binary {
        23 - depth_penalty
    } else {
        10 - depth_penalty
    }
}

fn size_score(size: u64) -> i32 {
    let megabytes = size / (1024 * 1024);
    // Under 1 MB: 3 points, 1 MB: 6 points, 64 MB and more: 21 points.
    let bits = 64 - (megabytes + 1).leading_zeros();
    (bits as i32 * 3).min(21)
}

fn icon_score(has_icon: Option<bool>) -> i32 {
    match has_icon {
        Some(true) => 10,
        Some(false) => -10,
        None => 0,
    }
}

/// Score of a candidate (higher is better).
pub fn score(title: &str, relative: &Path, size: u64, has_icon: Option<bool>) -> i32 {
    let stem = relative
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    title_score(title, &stem) + location_score(relative) + size_score(size) + icon_score(has_icon)
}

/// Content of a program file whose resources are to be read (`None` when too large).
fn read_program(path: &Path) -> Option<Vec<u8>> {
    if std::fs::metadata(path).ok()?.len() > MAX_ICON_SCAN {
        return None;
    }
    std::fs::read(path).ok()
}

/// Whether a program file has an icon, read from its resources (`None` when unknown).
pub fn has_icon(path: &Path) -> Option<bool> {
    let data = read_program(path)?;
    let pe = goblin::pe::PE::parse(&data).ok()?;
    let Some(resources) = pe.resource_data else {
        return Some(false);
    };
    let group = resources
        .entries()
        .find_by_id(goblin::pe::resource::RT_GROUP_ICON)
        .ok()?;
    Some(group.is_some())
}

/// Whether a program asks for administrator rights in its manifest (`None` when it
/// has no manifest or cannot be read).
pub fn requires_administrator(path: &Path) -> Option<bool> {
    let data = read_program(path)?;
    let pe = goblin::pe::PE::parse(&data).ok()?;
    let manifest = pe.resource_data?.manifest_data?;
    let text = String::from_utf8_lossy(manifest.data);
    Some(text.contains("requireAdministrator") || text.contains("highestAvailable"))
}

/// Normalised program name, used to tell apart really different candidates.
fn program_name(relative: &str) -> String {
    let stem = Path::new(relative)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    strip_engine_suffixes(&stem)
}

/// Programs in several subfolders and none at the root (the game and a crack, the game
/// and a bonus): the user chooses.
fn in_separate_folders(candidates: &[ExeCandidate]) -> bool {
    let mut folders = std::collections::BTreeSet::new();
    for candidate in candidates {
        match candidate.relative.split_once('/') {
            Some((folder, _)) => {
                let folder = folder.to_lowercase();
                // `x64` and `x86` builds of the same game are one choice.
                let binaries = BINARY_FOLDERS.contains(&folder.as_str()) || folder == "x86";
                folders.insert(if binaries { "bin".to_owned() } else { folder });
            }
            None => return false,
        }
    }
    folders.len() > 1
}

/// Lowest title score of a program that is the Windows version of the game.
const NAMED_AFTER_GAME: i32 = 45;

/// The programs with the emulator of an old game first, unless a Windows program is named
/// after the game. The user chooses when nothing tells how the emulator starts it.
fn started_by_emulator(
    root: &Path,
    title: &str,
    candidates: &[ExeCandidate],
) -> Option<ExeSelection> {
    let emulator = emulator::find(root)?;
    let position = candidates
        .iter()
        .position(|candidate| candidate.path == emulator.program)?;
    let is_named = |candidate: &ExeCandidate| {
        let stem = candidate.path.file_stem().unwrap_or_default();
        title_score(title, &stem.to_string_lossy()) >= NAMED_AFTER_GAME
    };
    if candidates.iter().any(is_named) {
        return None;
    }
    let mut candidates = candidates.to_vec();
    let mut first = candidates.remove(position);
    first.arguments = emulator::arguments(root, title, &emulator);
    let ambiguous = first.arguments.is_none();
    candidates.insert(0, first);
    Some(ExeSelection {
        candidates,
        ambiguous,
    })
}

/// Ranks the executables of an installation folder.
pub fn find_executables(root: &Path, title: &str) -> ExeSelection {
    find_executables_with(root, title, has_icon)
}

/// Ranks the executables of an installation folder with a custom icon check.
pub fn find_executables_with(
    root: &Path,
    title: &str,
    icon_check: impl Fn(&Path) -> Option<bool>,
) -> ExeSelection {
    let mut candidates: Vec<ExeCandidate> = list_tree(root, &[])
        .into_iter()
        .filter(|(path, _)| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
        })
        .filter_map(|(path, size)| {
            let relative = path.strip_prefix(root).ok()?.to_path_buf();
            if is_excluded(&relative) || is_dos_program(&path) {
                return None;
            }
            Some(ExeCandidate {
                score: score(title, &relative, size, None),
                relative: relative.to_string_lossy().replace('\\', "/"),
                path,
                size,
                has_icon: None,
                arguments: None,
            })
        })
        .collect();
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.score));
    for candidate in candidates.iter_mut().take(ICON_CHECKS) {
        candidate.has_icon = icon_check(&candidate.path);
        candidate.score += icon_score(candidate.has_icon);
    }
    candidates.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.relative.len().cmp(&b.relative.len()))
    });

    if let Some(selection) = started_by_emulator(root, title, &candidates) {
        return selection;
    }
    let ambiguous = match candidates.as_slice() {
        [] | [_] => false,
        [best, second, ..] => {
            let close = second.score >= best.score - 10;
            let different = program_name(&best.relative) != program_name(&second.relative);
            let unrelated = title_score(title, &program_name(&best.relative)) == 0;
            (close && different) || unrelated || in_separate_folders(&candidates)
        }
    };
    ExeSelection {
        candidates,
        ambiguous,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::tree;

    #[test]
    fn excluded_programs() {
        for name in [
            "unins000.exe",
            "Setup.exe",
            "vc_redist.x64.exe",
            "DXSETUP.exe",
            "UnityCrashHandler64.exe",
            "_CommonRedist/vcredist/x.exe",
            "Engine/Extras/Redist/en-us/UEPrereqSetup_x64.exe",
            "EasyAntiCheat/EasyAntiCheat_EOS_Setup.exe",
        ] {
            assert!(is_excluded(Path::new(name)), "{name}");
        }
        for name in [
            "Game.exe",
            "bin/Game.exe",
            "Binaries/Win64/Game-Win64-Shipping.exe",
        ] {
            assert!(!is_excluded(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn title_similarity() {
        assert_eq!(title_score("Hollow Knight", "hollow_knight"), 60);
        assert_eq!(title_score("Hollow Knight", "HollowKnight"), 60);
        assert_eq!(title_score("The Witcher 3: Wild Hunt", "witcher3"), 45);
        assert_eq!(title_score("Grand Theft Auto V", "GTAV"), 35);
        assert_eq!(title_score("Stardew Valley", "StardewModdingAPI"), 15);
        assert_eq!(title_score("Stardew Valley", "Stardew Valley"), 60);
        assert_eq!(title_score("Subnautica", "Subnautica-Win64-Shipping"), 60);
        assert_eq!(title_score("Hades", "unrelated"), 0);
    }

    #[test]
    fn root_programs_win() {
        let root = score("Hades", Path::new("Hades.exe"), 1024 * 1024, None);
        let nested = score("Hades", Path::new("x64/Hades.exe"), 1024 * 1024, None);
        let deep = score(
            "Hades",
            Path::new("tools/editor/Hades.exe"),
            1024 * 1024,
            None,
        );
        assert!(root > nested && nested > deep);
    }

    #[test]
    fn size_and_icon_matter() {
        assert!(size_score(64 * 1024 * 1024) > size_score(1024 * 1024));
        assert_eq!(size_score(1024 * 1024 * 1024 * 10), 21);
        assert!(icon_score(Some(true)) > icon_score(None));
    }

    #[test]
    fn picks_the_game_program() {
        let dir = tree(
            "pick",
            &[
                ("Hollow Knight.exe", 600_000),
                ("UnityCrashHandler64.exe", 1_400_000),
                ("unins000.exe", 3_000_000),
                ("tools/config.exe", 200_000),
            ],
        );
        let selection = find_executables_with(&dir, "Hollow Knight", |_| Some(true));
        assert_eq!(selection.best().unwrap().relative, "Hollow Knight.exe");
        assert_eq!(selection.candidates.len(), 2);
        assert!(!selection.ambiguous);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unreal_launcher_and_shipping_build_are_not_ambiguous() {
        let dir = tree(
            "unreal",
            &[
                ("Stray.exe", 300_000),
                (
                    "Hk_project/Binaries/Win64/Stray-Win64-Shipping.exe",
                    20_000_000,
                ),
            ],
        );
        let selection = find_executables_with(&dir, "Stray", |_| Some(true));
        assert_eq!(selection.best().unwrap().relative, "Stray.exe");
        assert!(!selection.ambiguous);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn programs_in_separate_folders_are_ambiguous() {
        let dir = tree(
            "separate",
            &[("Game/Hades.exe", 900_000), ("Crack/Hades.exe", 900_000)],
        );
        let selection = find_executables_with(&dir, "Hades", |_| Some(true));
        assert!(selection.ambiguous);
        // With a program at the root, the root one is chosen.
        let rooted = tree(
            "rooted",
            &[("Hades.exe", 900_000), ("Tools/Editor.exe", 300_000)],
        );
        let selection = find_executables_with(&rooted, "Hades", |_| Some(true));
        assert!(!selection.ambiguous);
        // 64-bit and 32-bit builds are not separate folders.
        let builds = tree(
            "builds",
            &[("x64/Hades.exe", 900_000), ("x86/Hades.exe", 800_000)],
        );
        let selection = find_executables_with(&builds, "Hades", |_| Some(true));
        assert!(!in_separate_folders(&selection.candidates));
        std::fs::remove_dir_all(&builds).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&rooted).unwrap();
    }

    #[test]
    fn unrelated_names_are_ambiguous() {
        let dir = tree("ambiguous", &[("start.exe", 500_000), ("run.exe", 400_000)]);
        let selection = find_executables_with(&dir, "Some Game", |_| None);
        assert!(selection.ambiguous);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
