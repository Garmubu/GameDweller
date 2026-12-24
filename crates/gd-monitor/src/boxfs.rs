//! Content of a box folder: files created or modified by the sandboxed programs, mapped
//! back to the paths they would have had on the real machine.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use gd_common::files::{base_name, is_program_file};
use serde::Serialize;

/// Folders of the real machine needed to map the box layout back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathMapping {
    /// `%USERPROFILE%` (box folder `user\current`).
    pub user_profile: Option<String>,
    /// `%ALLUSERSPROFILE%` (box folder `user\all`).
    pub all_users: Option<String>,
}

/// A file written in the box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoxFile {
    /// Path on the real machine (`C:\Windows\System32\x.dll`).
    pub path: String,
    #[serde(skip)]
    pub box_path: PathBuf,
    pub size: u64,
}

/// Files at the root of a box that belong to Sandboxie.
const BOX_METADATA: [&str; 3] = ["regh", "dont-use.txt", "desktop.ini"];

/// Most files examined in a box.
const MAX_FILES: usize = 200_000;

/// Real path of a path relative to the box folder (`drive\C\Windows` gives
/// `C:\Windows`).
pub fn host_path(relative: &str, mapping: &PathMapping) -> Option<String> {
    let normalized = relative.replace('/', "\\");
    let parts: Vec<&str> = normalized
        .split('\\')
        .filter(|part| !part.is_empty())
        .collect();
    let join = |base: &str, rest: &[&str]| {
        let base = base.trim_end_matches('\\');
        if rest.is_empty() {
            base.to_owned()
        } else {
            format!("{base}\\{}", rest.join("\\"))
        }
    };
    match parts.as_slice() {
        [area, drive, rest @ ..] if area.eq_ignore_ascii_case("drive") && drive.len() == 1 => {
            Some(join(&format!("{}:", drive.to_ascii_uppercase()), rest))
        }
        [area, scope, rest @ ..] if area.eq_ignore_ascii_case("user") => {
            if scope.eq_ignore_ascii_case("current") {
                mapping
                    .user_profile
                    .as_deref()
                    .map(|profile| join(profile, rest))
            } else if scope.eq_ignore_ascii_case("all") {
                mapping.all_users.as_deref().map(|all| join(all, rest))
            } else {
                None
            }
        }
        [area, server, share, rest @ ..] if area.eq_ignore_ascii_case("share") => {
            Some(join(&format!("\\\\{server}\\{share}"), rest))
        }
        _ => None,
    }
}

/// Path in the box folder of a real path (`C:\Users\Alice\AppData` gives
/// `user\current\AppData`, `D:\Games` gives `drive\D\Games`). The inverse of
/// [`host_path`].
pub fn box_relative(real: &str, mapping: &PathMapping) -> Option<String> {
    let real = real
        .strip_prefix(r"\\?\")
        .unwrap_or(real)
        .replace('/', "\\");
    let under = |base: &str| {
        let base = base.trim_end_matches('\\');
        let head = real.get(..base.len())?;
        let rest = &real[base.len()..];
        (head.eq_ignore_ascii_case(base) && (rest.is_empty() || rest.starts_with('\\')))
            .then(|| rest.trim_start_matches('\\').to_owned())
    };
    let join = |area: &str, rest: String| {
        if rest.is_empty() {
            area.to_owned()
        } else {
            format!("{area}\\{rest}")
        }
    };
    if let Some(rest) = mapping.user_profile.as_deref().and_then(under) {
        return Some(join(r"user\current", rest));
    }
    if let Some(rest) = mapping.all_users.as_deref().and_then(under) {
        return Some(join(r"user\all", rest));
    }
    let mut chars = real.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(drive), Some(':'), separator)
            if drive.is_ascii_alphabetic() && matches!(separator, None | Some('\\')) =>
        {
            Some(join(
                &format!(r"drive\{}", drive.to_ascii_uppercase()),
                real[2..].trim_start_matches('\\').to_owned(),
            ))
        }
        _ => None,
    }
}

/// Lists the files of a box, skipping Sandboxie's own files and the `ignored` real
/// paths (case-insensitive prefixes).
pub fn list_box_files(
    box_folder: &Path,
    mapping: &PathMapping,
    ignored: &[String],
) -> Vec<BoxFile> {
    let ignored: Vec<String> = ignored.iter().map(|path| path.to_lowercase()).collect();
    let mut files = Vec::new();
    let mut stack = vec![box_folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                stack.push(path);
                continue;
            }
            let Ok(relative) = path.strip_prefix(box_folder) else {
                continue;
            };
            let relative = relative.to_string_lossy().replace('/', "\\");
            if !relative.contains('\\') {
                let lower = relative.to_lowercase();
                if BOX_METADATA.iter().any(|name| lower.starts_with(name)) {
                    continue;
                }
            }
            let Some(real) = host_path(&relative, mapping) else {
                continue;
            };
            let lower = real.to_lowercase();
            if ignored
                .iter()
                .any(|prefix| lower.starts_with(prefix.as_str()))
            {
                continue;
            }
            files.push(BoxFile {
                path: real,
                size: entry.metadata().map(|meta| meta.len()).unwrap_or(0),
                box_path: path,
            });
            if files.len() >= MAX_FILES {
                return files;
            }
        }
    }
    files.sort_by(|a, b| Ord::cmp(a.path.as_str(), b.path.as_str()));
    files
}

/// A message written by the Sandboxie service to its log file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoggedMessage {
    pub code: u32,
    pub text: String,
    /// When it was written (Unix epoch milliseconds), read from the line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<i64>,
}

/// Time of a log line starting with its local date and time (`2026-12-05 10:00:51`).
fn line_time(line: &str, local_offset_ms: i64) -> Option<i64> {
    let stamp = line.get(..19)?;
    let number = |range: std::ops::Range<usize>| stamp.get(range)?.parse::<i64>().ok();
    let separators = [(4, '-'), (7, '-'), (10, ' '), (13, ':'), (16, ':')];
    if !separators
        .iter()
        .all(|(index, separator)| stamp[*index..].starts_with(*separator))
    {
        return None;
    }
    let local = gd_common::time::civil_ms(
        number(0..4)?,
        number(5..7)?,
        number(8..10)?,
        number(11..13)?,
        number(14..16)?,
        number(17..19)?,
    );
    Some(local - local_offset_ms)
}

/// Messages of a box in the service log
/// (`2026-12-05 10:00:51 SBIE1307 Program cannot access … - powershell.exe [GD_Test_1]`).
/// `local_offset_ms` turns the local time of the lines into UTC.
pub fn parse_log(text: &str, box_name: &str, local_offset_ms: i64) -> Vec<LoggedMessage> {
    // `[GD_Test_1]`, or `[GD_Test_1 / 209715200]` with the size of a file
    let markers = [format!("[{box_name}]"), format!("[{box_name} /")];
    text.lines()
        .filter(|line| markers.iter().any(|marker| line.contains(marker)))
        .filter_map(|line| {
            let start = line.find("SBIE")?;
            let rest = &line[start + 4..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            let code = digits.parse::<u32>().ok()?;
            Some(LoggedMessage {
                code,
                text: line[start..].trim().to_owned(),
                time: line_time(line.trim_start(), local_offset_ms),
            })
        })
        .collect()
}

/// Message of Sandboxie when a program changes a file too big to be copied into the box.
const FILE_TOO_LARGE: u32 = 2102;

/// Files that Sandboxie refused to copy into the box, from its messages
/// (`SBIE2102 File is too large to copy into sandbox - data.pak [GD_Test_1 / 209715200]`):
/// the programs could not change them.
pub fn files_too_large(messages: &[LoggedMessage]) -> Vec<String> {
    let mut files: Vec<String> = messages
        .iter()
        .filter(|message| message.code == FILE_TOO_LARGE)
        .map(|message| {
            let text = &message.text;
            let text = text
                .split_once(" - ")
                .map_or(text.as_str(), |(_, name)| name);
            text.rsplit_once(" [")
                .map_or(text, |(name, _)| name)
                .trim()
                .to_owned()
        })
        .collect();
    files.sort();
    files.dedup();
    files
}

/// What a test changed in the folder of the installed game, as seen from the box: nothing
/// is written in the real folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameChanges {
    pub added: usize,
    pub modified: usize,
    /// Programs and libraries of the game that were replaced, the first ones.
    pub replaced_programs: Vec<String>,
}

/// Programs listed at most in [`GameChanges`].
const MAX_REPLACED_PROGRAMS: usize = 50;

/// The installed game whose update is tested.
#[derive(Debug, Clone, Default)]
pub struct InstalledGame {
    /// Folder of the game (real path).
    pub folder: String,
    /// Files it had before the test, `/` separated.
    pub files: BTreeSet<String>,
    /// The real folder changed during the test: what was tested is not known for sure.
    pub changed: bool,
}

impl InstalledGame {
    /// Whether a file named by a message of Sandboxie (name or path) is one of the game.
    pub fn has_file(&self, name: &str) -> bool {
        let name = base_name(name);
        self.files
            .iter()
            .any(|path| base_name(path).eq_ignore_ascii_case(name))
    }

    /// The files of the box that belong to the game, compared with the installed ones.
    pub fn changes(&self, files: &[BoxFile]) -> GameChanges {
        let before: BTreeSet<String> = self.files.iter().map(|path| path.to_lowercase()).collect();
        let folder = self.folder.replace('/', "\\").to_lowercase();
        let prefix = format!("{}\\", folder.trim_end_matches('\\'));
        let mut changes = GameChanges::default();
        for file in files {
            let lower = file.path.to_lowercase();
            let Some(relative) = lower.strip_prefix(&prefix) else {
                continue;
            };
            if !before.contains(&relative.replace('\\', "/")) {
                changes.added += 1;
                continue;
            }
            changes.modified += 1;
            if is_program_file(relative) && changes.replaced_programs.len() < MAX_REPLACED_PROGRAMS
            {
                let shown = file.path.get(prefix.len()..).unwrap_or(relative);
                changes.replaced_programs.push(shown.to_owned());
            }
        }
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapping() -> PathMapping {
        PathMapping {
            user_profile: Some(r"C:\Users\Alice".into()),
            all_users: Some(r"C:\ProgramData".into()),
        }
    }

    #[test]
    fn maps_box_paths() {
        let mapping = mapping();
        assert_eq!(
            host_path(r"drive\C\Windows\System32\evil.dll", &mapping).as_deref(),
            Some(r"C:\Windows\System32\evil.dll")
        );
        assert_eq!(
            host_path("drive/d/Games/x.exe", &mapping).as_deref(),
            Some(r"D:\Games\x.exe")
        );
        assert_eq!(
            host_path(r"user\current\AppData\Roaming\x.exe", &mapping).as_deref(),
            Some(r"C:\Users\Alice\AppData\Roaming\x.exe")
        );
        assert_eq!(
            host_path(r"user\all\Microsoft\Windows\Start Menu\x.lnk", &mapping).as_deref(),
            Some(r"C:\ProgramData\Microsoft\Windows\Start Menu\x.lnk")
        );
        assert_eq!(
            host_path(r"share\server\games\x.exe", &mapping).as_deref(),
            Some(r"\\server\games\x.exe")
        );
        assert_eq!(host_path("RegHive", &mapping), None);
        assert_eq!(host_path(r"user\current\x", &PathMapping::default()), None);
        for relative in [
            r"drive\C\Windows\System32\evil.dll",
            r"drive\D\Games\x.exe",
            r"user\current\AppData\Roaming\x.exe",
            r"user\all\Microsoft\x.lnk",
        ] {
            let real = host_path(relative, &mapping).unwrap();
            assert_eq!(box_relative(&real, &mapping).as_deref(), Some(relative));
        }
        assert_eq!(
            box_relative(r"\\?\d:\Jeux\Game", &mapping).as_deref(),
            Some(r"drive\D\Jeux\Game")
        );
        assert_eq!(
            box_relative(r"c:\users\alice", &mapping).as_deref(),
            Some(r"user\current")
        );
        // Another user is not the current profile.
        assert_eq!(
            box_relative(r"C:\Users\Alice2\x", &mapping).as_deref(),
            Some(r"drive\C\Users\Alice2\x")
        );
        assert_eq!(box_relative(r"\\server\share\x", &mapping), None);
    }

    #[test]
    fn files_too_large_are_named() {
        let log = "2026-12-24 10:00:51 SBIE2102 File is too large to copy into sandbox - data - 1.pak [GD_Test_1 / 209715200]\n\
             2026-12-24 10:00:52 SBIE2102 File is too large to copy into sandbox - other.pak [GD_Test_12 / 5]\n\
             2026-12-24 10:00:53 SBIE1307 Program cannot access the Internet - Game.exe [GD_Test_1]";
        let messages = parse_log(log, "GD_Test_1", 0);
        assert_eq!(messages.len(), 2);
        assert_eq!(files_too_large(&messages), ["data - 1.pak"]);
        assert!(files_too_large(&messages[1..]).is_empty());
    }

    #[test]
    fn changes_of_the_installed_game_are_counted() {
        let game = InstalledGame {
            folder: r"D:\Jeux\Hades".into(),
            files: ["Hades.exe", "Data/level0", "Data/plugin.dll"]
                .map(str::to_owned)
                .into(),
            changed: false,
        };
        let file = |path: &str| BoxFile {
            path: path.into(),
            box_path: PathBuf::new(),
            size: 1,
        };
        let changes = game.changes(&[
            file(r"D:\jeux\hades\HADES.EXE"),
            file(r"D:\Jeux\Hades\Data\level0"),
            file(r"D:\Jeux\Hades\Data\level1"),
            file(r"D:\Jeux\Hades\new.dll"),
            file(r"D:\Jeux\Hades 2\Hades.exe"),
            file(r"C:\Windows\x.dll"),
        ]);
        assert!(game.has_file("LEVEL0") && game.has_file(r"D:\Jeux\Hades\Data\level0"));
        assert!(!game.has_file("webcacheV01.dat"));
        assert_eq!((changes.added, changes.modified), (2, 2));
        assert_eq!(changes.replaced_programs, ["HADES.EXE"]);
    }

    #[test]
    fn lists_box_files() {
        let root = std::env::temp_dir().join(format!("gd-boxfs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let windows = root
            .join("drive")
            .join("C")
            .join("Windows")
            .join("System32");
        std::fs::create_dir_all(&windows).unwrap();
        std::fs::write(windows.join("evil.dll"), b"MZ").unwrap();
        let probe = root.join("drive").join("C").join("gd-probe");
        std::fs::create_dir_all(&probe).unwrap();
        std::fs::write(probe.join("result.json"), b"{}").unwrap();
        std::fs::write(root.join("RegHive"), b"regf").unwrap();
        std::fs::write(root.join("DONT-USE.TXT"), b"").unwrap();
        let files = list_box_files(&root, &mapping(), &[r"C:\gd-probe".to_owned()]);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, r"C:\Windows\System32\evil.dll");
        assert_eq!(files[0].size, 2);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
