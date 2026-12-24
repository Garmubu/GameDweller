//! File system helpers: copying and moving folders, safe paths.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use gd_common::files::is_reserved_name;

use crate::error::{InstallError, Result};
use crate::progress::ByteProgress;

/// Joins a relative path coming from an archive to `base`, refusing absolute paths and
/// parent components.
pub fn safe_join(base: &Path, relative: &str) -> Result<PathBuf> {
    let normalized = relative.replace('\\', "/");
    let mut path = base.to_path_buf();
    let mut depth = 0usize;
    for component in Path::new(&normalized).components() {
        match component {
            Component::Normal(part) => {
                let text = part.to_string_lossy();
                if text.contains(':') || text.contains('\0') {
                    return Err(InstallError::UnsafePath(relative.to_owned()));
                }
                path.push(part);
                depth += 1;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(InstallError::UnsafePath(relative.to_owned()));
            }
        }
    }
    if depth == 0 {
        return Err(InstallError::UnsafePath(relative.to_owned()));
    }
    Ok(path)
}

/// Walks a folder down to `max_depth` folder levels, skipping `excluded` paths, and gives
/// each file with its depth (0 for the files of `root`). Unreadable entries are skipped.
fn walk(
    root: &Path,
    max_depth: usize,
    excluded: &[PathBuf],
    mut file: impl FnMut(&fs::DirEntry, PathBuf, usize),
) {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if is_excluded(&path, excluded) {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() && depth < max_depth {
                stack.push((path, depth + 1));
            } else if file_type.is_file() {
                file(&entry, path, depth);
            }
        }
    }
}

/// Lists the files of a folder recursively with their size, skipping `excluded` paths.
pub fn list_tree(root: &Path, excluded: &[PathBuf]) -> Vec<(PathBuf, u64)> {
    let mut files = Vec::new();
    walk(root, usize::MAX, excluded, |entry, path, _| {
        files.push((path, entry.metadata().map(|meta| meta.len()).unwrap_or(0)));
    });
    files.sort();
    files
}

/// Lists the files of a folder down to `max_depth` folder levels, with their depth,
/// shallowest first, skipping `excluded` paths.
pub fn list_files(root: &Path, max_depth: usize, excluded: &[PathBuf]) -> Vec<(PathBuf, usize)> {
    let mut found = Vec::new();
    walk(root, max_depth, excluded, |_, path, depth| {
        found.push((path, depth))
    });
    found.sort_by(|a, b| Ord::cmp(&(a.1, a.0.as_os_str()), &(b.1, b.0.as_os_str())));
    found
}

/// Extensions of the files that accompany a release without being part of the game:
/// links and pages of download sites, notes, checksums, pictures.
const SIDE_FILE_EXTENSIONS: [&str; 16] = [
    "url", "lnk", "html", "htm", "txt", "nfo", "diz", "sfv", "md5", "jpg", "jpeg", "png", "gif",
    "pdf", "rtf", "website",
];

/// Whether a file only accompanies a release (link, note, checksum, picture).
pub fn is_side_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        let extension = extension.to_string_lossy().to_lowercase();
        SIDE_FILE_EXTENSIONS.contains(&extension.as_str())
    })
}

/// Whether a file is a link or a web page (reported when it is left out).
pub fn is_link_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        let extension = extension.to_string_lossy().to_lowercase();
        ["url", "lnk", "html", "htm", "website"].contains(&extension.as_str())
    })
}

/// Whether `path` is one of the excluded files (or inside an excluded folder), or a
/// partial file left by the torrent client (`*.!qB`, `.unwanted` folders).
pub fn is_excluded(path: &Path, excluded: &[PathBuf]) -> bool {
    let partial = path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy();
        name.ends_with(".!qB") || name == ".unwanted"
    });
    partial || excluded.iter().any(|item| path.starts_with(item))
}

/// Folder name for a game title, valid on Windows (`Half-Life 2: Episode One` gives
/// `Half-Life 2 - Episode One`).
pub fn folder_name(title: &str) -> String {
    let mut name = String::with_capacity(title.len());
    for c in title.chars() {
        match c {
            ':' => name.push_str(" -"),
            '<' | '>' | '"' | '/' | '\\' | '|' | '?' | '*' => name.push(' '),
            c if c.is_control() => {}
            c => name.push(c),
        }
    }
    let collapsed = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed: String = collapsed
        .trim_end_matches(['.', ' '])
        .chars()
        .take(120)
        .collect();
    let trimmed = trimmed.trim_end_matches(['.', ' ']).to_owned();
    if trimmed.is_empty() {
        return "Game".to_owned();
    }
    if is_reserved_name(&trimmed) {
        format!("{trimmed} (game)")
    } else {
        trimmed
    }
}

/// Wrapping folders skipped at most.
const MAX_WRAPPERS: usize = 4;

/// The folder holding the game inside a download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameRoot {
    pub path: PathBuf,
    /// Side files of the wrapping folders, left out of the installation.
    pub dropped: Vec<PathBuf>,
    /// Wrapping folders were found but the folder inside held no program of the game:
    /// the download folder was kept.
    pub kept: bool,
}

/// The content of a release: wrapping folders, which hold one subfolder and only side files
/// (links and notes of a download site), are skipped, 4 levels at most (`Game-GROUP/Game/…`
/// gives `Game-GROUP/Game`). A folder with a program, a library or several subfolders is
/// never skipped; `excluded` files are ignored. Returns the folder and the side files
/// skipped.
pub(crate) fn unwrapped(root: &Path, excluded: &[PathBuf]) -> (PathBuf, Vec<PathBuf>) {
    let mut current = root.to_path_buf();
    let mut dropped = Vec::new();
    for _ in 0..MAX_WRAPPERS {
        let Ok(entries) = fs::read_dir(&current) else {
            break;
        };
        let mut folders = Vec::new();
        let mut side_files = Vec::new();
        let mut other = false;
        for entry in entries.flatten() {
            let path = entry.path();
            if is_excluded(&path, excluded) {
                continue;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind) if kind.is_file() && is_side_file(&path) => side_files.push(path),
                _ => other = true,
            }
        }
        match folders.as_slice() {
            [single] if !other => {
                dropped.append(&mut side_files);
                current = single.clone();
            }
            _ => break,
        }
    }
    (current, dropped)
}

/// The folder holding the game, inside the wrapping folders of the release. It must hold a
/// program within 2 levels or the marker of a known engine; otherwise `root` is kept.
pub fn effective_root(root: &Path, excluded: &[PathBuf]) -> GameRoot {
    let (current, dropped) = unwrapped(root, excluded);
    if current != root && !holds_a_game(&current) {
        return GameRoot {
            path: root.to_path_buf(),
            dropped: Vec::new(),
            kept: true,
        };
    }
    GameRoot {
        path: current,
        dropped,
        kept: false,
    }
}

/// Game engine recognised by the files of a game folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Unity,
    Unreal,
    Godot,
    GameMaker,
}

impl Engine {
    pub fn as_str(self) -> &'static str {
        match self {
            Engine::Unity => "unity",
            Engine::Unreal => "unreal",
            Engine::Godot => "godot",
            Engine::GameMaker => "gamemaker",
        }
    }
}

/// Engine of a game folder, by its markers: Unity `<name>_Data` with `UnityPlayer.dll` (or
/// `MonoBleedingEdge`), Unreal `Engine`, Godot `.pck`, GameMaker `data.win`.
pub fn engine(folder: &Path) -> Option<Engine> {
    let entries = fs::read_dir(folder).ok()?;
    let names: Vec<(String, bool)> = entries
        .flatten()
        .map(|entry| {
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            (entry.file_name().to_string_lossy().to_lowercase(), is_dir)
        })
        .collect();
    let has = |name: &str, dir: bool| names.iter().any(|(n, d)| n == name && *d == dir);
    let unity = has("unityplayer.dll", false)
        && names
            .iter()
            .any(|(name, dir)| *dir && name.ends_with("_data"));
    if unity || has("monobleedingedge", true) {
        Some(Engine::Unity)
    } else if has("engine", true) {
        Some(Engine::Unreal)
    } else if names
        .iter()
        .any(|(name, dir)| !dir && name.ends_with(".pck"))
    {
        Some(Engine::Godot)
    } else if has("data.win", false) {
        Some(Engine::GameMaker)
    } else {
        None
    }
}

/// A program of the game within 2 levels, or the marker of a known engine (Unity
/// `<name>_Data` with `UnityPlayer.dll`, Unreal `Engine`, Mono `MonoBleedingEdge`).
pub fn holds_a_game(folder: &Path) -> bool {
    let has_program = list_files(folder, 2, &[]).iter().any(|(path, _)| {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
            && path
                .strip_prefix(folder)
                .is_ok_and(|relative| !crate::executables::is_excluded(relative))
    });
    has_program || matches!(engine(folder), Some(Engine::Unity | Engine::Unreal))
}

/// Whether a folder is missing or empty.
pub fn is_empty_dir(path: &Path) -> bool {
    fs::read_dir(path).map_or(true, |mut entries| entries.next().is_none())
}

pub(crate) fn copy_file(
    source: &Path,
    target: &Path,
    progress: &mut ByteProgress<'_>,
) -> Result<()> {
    let mut input = fs::File::open(source).map_err(|error| InstallError::io(source, error))?;
    write_stream(&mut input, target, progress, |error| {
        InstallError::io(source, error)
    })
}

/// Writes everything `reader` gives to `target` (created with its folders), counting the
/// bytes in `progress` and stopping when it is cancelled. `read_error` describes a failed read.
pub(crate) fn write_stream(
    reader: &mut dyn Read,
    target: &Path,
    progress: &mut ByteProgress<'_>,
    read_error: impl Fn(std::io::Error) -> InstallError,
) -> Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| InstallError::io(parent, error))?;
    }
    let mut output = fs::File::create(target).map_err(|error| InstallError::io(target, error))?;
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        if progress.cancelled() {
            return Err(InstallError::Cancelled);
        }
        let read = reader.read(&mut buffer).map_err(&read_error)?;
        if read == 0 {
            break;
        }
        output
            .write_all(&buffer[..read])
            .map_err(|error| InstallError::io(target, error))?;
        progress.add(read as u64);
    }
    output
        .flush()
        .map_err(|error| InstallError::io(target, error))
}

/// Copies the content of `source` into `target`, skipping excluded paths.
pub(crate) fn copy_tree(
    source: &Path,
    target: &Path,
    excluded: &[PathBuf],
    progress: &mut ByteProgress<'_>,
) -> Result<u64> {
    let files = list_tree(source, excluded);
    let mut count = 0;
    for (path, _) in &files {
        let Ok(relative) = path.strip_prefix(source) else {
            continue;
        };
        progress.set_detail(relative.to_string_lossy());
        copy_file(path, &target.join(relative), progress)?;
        count += 1;
    }
    progress.finish();
    Ok(count)
}

/// Size and date of each file of a folder, by its path (`/` separated): two equal results
/// mean that nothing was written in between.
pub fn fingerprint(root: &Path) -> BTreeMap<String, (u64, Option<SystemTime>)> {
    let mut files = BTreeMap::new();
    walk(root, usize::MAX, &[], |entry, path, _| {
        if let (Ok(relative), Ok(metadata)) = (path.strip_prefix(root), entry.metadata()) {
            files.insert(
                relative.to_string_lossy().replace('\\', "/"),
                (metadata.len(), metadata.modified().ok()),
            );
        }
    });
    files
}

/// Total size of a list of files.
pub fn total_size(files: &[(PathBuf, u64)]) -> u64 {
    files.iter().map(|(_, size)| size).sum()
}

/// Moves a file that the caller owns to `target` (renamed when possible, copied otherwise).
pub(crate) fn move_file(
    source: &Path,
    target: &Path,
    progress: &mut ByteProgress<'_>,
) -> Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| InstallError::io(parent, error))?;
    }
    if fs::rename(source, target).is_ok() {
        return Ok(());
    }
    copy_file(source, target, progress)
}

/// Moves the content of `source` into `target` (renaming when possible, copying
/// otherwise).
pub(crate) fn move_tree(
    source: &Path,
    target: &Path,
    progress: &mut ByteProgress<'_>,
) -> Result<()> {
    fs::create_dir_all(target).map_err(|error| InstallError::io(target, error))?;
    let entries = fs::read_dir(source).map_err(|error| InstallError::io(source, error))?;
    for entry in entries.flatten() {
        if progress.cancelled() {
            return Err(InstallError::Cancelled);
        }
        let from = entry.path();
        let to = target.join(entry.file_name());
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !is_dir {
            move_file(&from, &to, progress)?;
        } else if fs::rename(&from, &to).is_err() {
            copy_tree(&from, &to, &[], progress)?;
        }
    }
    progress.finish();
    Ok(())
}

/// Removes a folder, ignoring a missing one.
pub fn remove_dir(path: &Path) {
    if path.exists()
        && let Err(error) = fs::remove_dir_all(path)
    {
        tracing::warn!(path = %path.display(), %error, "could not remove a temporary folder");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gd-fsops-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn safe_join_refuses_escapes() {
        let base = Path::new("base");
        assert_eq!(
            safe_join(base, "dir/file.txt").unwrap(),
            base.join("dir").join("file.txt")
        );
        assert_eq!(
            safe_join(base, "dir\\sub\\file.txt").unwrap(),
            base.join("dir").join("sub").join("file.txt")
        );
        assert!(safe_join(base, "../evil.exe").is_err());
        assert!(safe_join(base, "dir/../../evil.exe").is_err());
        assert!(safe_join(base, "/etc/passwd").is_err());
        assert!(safe_join(base, "").is_err());
        assert!(safe_join(base, "C:evil").is_err());
    }

    #[test]
    fn folder_names_are_valid_on_windows() {
        assert_eq!(
            folder_name("Half-Life 2: Episode One"),
            "Half-Life 2 - Episode One"
        );
        assert_eq!(folder_name("What/If? <Test>"), "What If Test");
        assert_eq!(folder_name("Trailing dots..."), "Trailing dots");
        assert_eq!(folder_name("CON"), "CON (game)");
        assert_eq!(folder_name("  "), "Game");
        assert_eq!(folder_name("Ōkami HD"), "Ōkami HD");
    }

    #[test]
    fn a_fingerprint_tells_what_was_written() {
        let dir = temp_dir("fingerprint");
        fs::create_dir_all(dir.join("data")).unwrap();
        fs::write(dir.join("data/level.pak"), b"1234").unwrap();
        let before = fingerprint(&dir);
        assert_eq!(before.keys().collect::<Vec<_>>(), ["data/level.pak"]);
        assert_eq!(fingerprint(&dir), before);
        fs::write(dir.join("data/level.pak"), b"12345").unwrap();
        assert_ne!(fingerprint(&dir), before);
        fs::remove_dir_all(&dir).unwrap();
        assert!(fingerprint(&dir).is_empty());
    }

    #[test]
    fn partial_files_are_excluded() {
        assert!(is_excluded(Path::new("dl/game.bin.!qB"), &[]));
        assert!(is_excluded(Path::new("dl/.unwanted"), &[]));
        assert!(!is_excluded(Path::new("dl/game.bin"), &[]));
    }

    #[test]
    fn effective_root_skips_single_folders() {
        let dir = temp_dir("root");
        let inner = dir.join("Game-GROUP").join("Game");
        fs::create_dir_all(inner.join("bin")).unwrap();
        fs::write(inner.join("game.exe"), b"MZ").unwrap();
        let root = effective_root(&dir, &[]);
        assert_eq!(root.path, inner);
        assert!(root.dropped.is_empty() && !root.kept);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn effective_root_skips_wrapping_folders_with_links() {
        // A download site wraps the game in two folders with its links and readme.
        let dir = temp_dir("wrappers");
        let outer = dir.join("Hollow.Knight.v1.5.78");
        let game = outer.join("Hollow.Knight.v1.5.78");
        fs::create_dir_all(game.join("Hollow Knight_Data")).unwrap();
        fs::write(dir.join("Visit our site.url"), b"[InternetShortcut]").unwrap();
        fs::write(outer.join("README.txt"), b"downloaded from").unwrap();
        fs::write(outer.join("site.html"), b"<html>").unwrap();
        fs::write(game.join("Hollow Knight.exe"), b"MZ").unwrap();
        fs::write(game.join("UnityPlayer.dll"), b"MZ").unwrap();
        let root = effective_root(&dir, &[]);
        assert_eq!(root.path, game);
        let mut dropped: Vec<String> = root
            .dropped
            .iter()
            .filter_map(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .collect();
        dropped.sort();
        assert_eq!(dropped, ["README.txt", "Visit our site.url", "site.html"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn effective_root_stops_at_programs_and_several_folders() {
        let dir = temp_dir("stops");
        fs::create_dir_all(dir.join("Game").join("Crack")).unwrap();
        fs::create_dir_all(dir.join("Game").join("Game")).unwrap();
        fs::write(dir.join("Game").join("Game").join("game.exe"), b"MZ").unwrap();
        fs::write(dir.join("Game").join("Crack").join("game.exe"), b"MZ").unwrap();
        // Two subfolders: the root stays on the folder that holds them.
        assert_eq!(effective_root(&dir, &[]).path, dir.join("Game"));

        let lib = temp_dir("library");
        fs::create_dir_all(lib.join("Game").join("data")).unwrap();
        fs::write(lib.join("steam_api.dll"), b"MZ").unwrap();
        fs::write(lib.join("Game").join("data").join("game.exe"), b"MZ").unwrap();
        assert_eq!(effective_root(&lib, &[]).path, lib);
        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&lib).unwrap();
    }

    #[test]
    fn effective_root_keeps_the_folder_without_a_game() {
        // After 4 wrapping levels, the folder holds no program within 2 levels.
        let dir = temp_dir("kept");
        let deep = ["Wrapper", "a", "b", "c", "d", "e", "f"]
            .iter()
            .fold(dir.clone(), |path, part| path.join(part));
        fs::create_dir_all(&deep).unwrap();
        fs::write(dir.join("info.nfo"), b"x").unwrap();
        fs::write(deep.join("game.exe"), b"MZ").unwrap();
        let root = effective_root(&dir, &[]);
        assert_eq!(root.path, dir);
        assert!(root.kept && root.dropped.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn engine_markers() {
        let dir = temp_dir("engines");
        fs::create_dir_all(dir.join("Engine")).unwrap();
        assert!(holds_a_game(&dir));
        let unity = temp_dir("unity");
        fs::create_dir_all(unity.join("Game_Data")).unwrap();
        assert!(!holds_a_game(&unity));
        fs::write(unity.join("UnityPlayer.dll"), b"MZ").unwrap();
        assert!(holds_a_game(&unity));
        assert_eq!(engine(&dir), Some(Engine::Unreal));
        assert_eq!(engine(&unity), Some(Engine::Unity));
        let godot = temp_dir("godot");
        fs::write(godot.join("Game.pck"), b"GDPC").unwrap();
        assert_eq!(engine(&godot), Some(Engine::Godot));
        // Godot and GameMaker games always come with their program.
        assert!(!holds_a_game(&godot));
        let gamemaker = temp_dir("gamemaker");
        fs::write(gamemaker.join("data.win"), b"FORM").unwrap();
        assert_eq!(engine(&gamemaker), Some(Engine::GameMaker));
        assert_eq!(engine(&dir.join("missing")), None);
        assert_eq!(Engine::GameMaker.as_str(), "gamemaker");
        for folder in [dir, unity, godot, gamemaker] {
            fs::remove_dir_all(&folder).unwrap();
        }
    }

    #[test]
    fn side_files() {
        assert!(is_side_file(Path::new("Visit us.URL")));
        assert!(is_side_file(Path::new("game.nfo")));
        assert!(!is_side_file(Path::new("game.exe")));
        assert!(!is_side_file(Path::new("data.pak")));
        assert!(is_link_file(Path::new("site.html")));
        assert!(!is_link_file(Path::new("readme.txt")));
    }

    #[test]
    fn list_tree_skips_excluded() {
        let dir = temp_dir("list");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("a.bin"), b"1234").unwrap();
        fs::write(dir.join("sub").join("b.lnk"), b"12").unwrap();
        let files = list_tree(&dir, &[dir.join("sub").join("b.lnk")]);
        assert_eq!(files, vec![(dir.join("a.bin"), 4)]);
        assert!(is_empty_dir(&dir.join("missing")));
        assert!(!is_empty_dir(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }
}
