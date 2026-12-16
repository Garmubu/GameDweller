//! Content of a box folder: files created or modified by the sandboxed programs, mapped
//! back to the paths they would have had on the real machine.

use std::path::{Path, PathBuf};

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

/// The service writes its log in UTF-16 (little endian) or in UTF-8.
pub fn decode_log(bytes: &[u8]) -> String {
    let utf16 = bytes.starts_with(&[0xFF, 0xFE])
        || (bytes.len() >= 2 && bytes.iter().skip(1).step_by(2).take(64).all(|b| *b == 0));
    if utf16 {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .filter(|unit| *unit != 0xFEFF)
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Messages of a box in the service log
/// (`2026-12-05 10:00:51 SBIE1307 Program cannot access … - powershell.exe [GD_Test_1]`).
/// `local_offset_ms` turns the local time of the lines into UTC.
pub fn parse_log(text: &str, box_name: &str, local_offset_ms: i64) -> Vec<LoggedMessage> {
    let marker = format!("[{box_name}]");
    text.lines()
        .filter(|line| line.contains(&marker))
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

    #[test]
    fn parses_the_service_log() {
        let log = "2026-12-05 10:00:51 SBIE1307 Program cannot access the Internet due to restrictions - powershell.exe [GD_Test_1]\r\n\
                   2026-12-05 10:00:52 SBIE2103 Program cannot start driver - x.sys [Other]\r\n\
                   2026-12-05 10:00:53 SBIE2214 Request to start service denied - Evil [GD_Test_1]\r\n";
        let messages = parse_log(log, "GD_Test_1", 3_600_000);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].code, 1307);
        assert!(messages[1].text.starts_with("SBIE2214"));
        // Local time one hour east of Greenwich.
        assert_eq!(
            messages[0].time,
            Some(gd_common::time::civil_ms(2026, 12, 5, 9, 0, 51))
        );
        assert_eq!(parse_log("SBIE1307 x [B]", "B", 0)[0].time, None);

        let utf16: Vec<u8> = [0xFEFFu16]
            .into_iter()
            .chain("SBIE1307 x [B]".encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode_log(&utf16), "SBIE1307 x [B]");
        assert_eq!(decode_log(b"plain"), "plain");
    }
}
