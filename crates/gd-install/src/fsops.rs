//! File system helpers: copying and moving folders, safe paths.

use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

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

/// Lists the files of a folder recursively with their size, skipping `excluded` paths.
pub fn list_tree(root: &Path, excluded: &[PathBuf]) -> Vec<(PathBuf, u64)> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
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
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                files.push((path, size));
            }
        }
    }
    files.sort();
    files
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

/// Names Windows reserves for devices.
const RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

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
    let stem = trimmed.split('.').next().unwrap_or_default().to_uppercase();
    if RESERVED_NAMES.contains(&stem.as_str()) {
        format!("{trimmed} (game)")
    } else {
        trimmed
    }
}

/// The folder holding the actual content: single nested folders are skipped
/// (`Game-GROUP/Game/…` gives `Game-GROUP/Game`).
pub fn effective_root(root: &Path) -> PathBuf {
    let mut current = root.to_path_buf();
    for _ in 0..3 {
        let Ok(entries) = fs::read_dir(&current) else {
            break;
        };
        let entries: Vec<_> = entries.flatten().collect();
        match entries.as_slice() {
            [single] if single.file_type().is_ok_and(|kind| kind.is_dir()) => {
                current = single.path();
            }
            _ => break,
        }
    }
    current
}

/// Whether a folder is missing or empty.
pub fn is_empty_dir(path: &Path) -> bool {
    fs::read_dir(path).map_or(true, |mut entries| entries.next().is_none())
}

fn copy_file(source: &Path, target: &Path, progress: &mut ByteProgress<'_>) -> Result<()> {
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

/// Total size of a list of files.
pub fn total_size(files: &[(PathBuf, u64)]) -> u64 {
    files.iter().map(|(_, size)| size).sum()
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
        if fs::rename(&from, &to).is_ok() {
            continue;
        }
        if is_dir {
            copy_tree(&from, &to, &[], progress)?;
        } else {
            copy_file(&from, &to, progress)?;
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
        assert_eq!(effective_root(&dir), inner);
        fs::remove_dir_all(&dir).unwrap();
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
