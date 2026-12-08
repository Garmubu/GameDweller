//! Rules applied to the file list of a torrent, before its content is downloaded.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::severity::{RiskFlag, Severity};

/// Extensions that run code on double-click and have nothing to do in a game release.
pub const DANGEROUS_EXTENSIONS: [&str; 13] = [
    "scr", "lnk", "bat", "cmd", "vbs", "vbe", "js", "jse", "wsf", "ps1", "hta", "pif", "com",
];

/// Executable extensions (used to detect double extensions).
const EXECUTABLE_EXTENSIONS: [&str; 15] = [
    "exe", "scr", "com", "pif", "bat", "cmd", "lnk", "msi", "vbs", "js", "ps1", "hta", "jar",
    "cpl", "wsf",
];

/// Extensions of documents and media that malware pretends to be.
const DECOY_EXTENSIONS: [&str; 22] = [
    "pdf", "doc", "docx", "txt", "rtf", "nfo", "jpg", "jpeg", "png", "gif", "bmp", "mp3", "mp4",
    "avi", "mkv", "wav", "xls", "xlsx", "zip", "rar", "7z", "iso",
];

const ARCHIVE_EXTENSIONS: [&str; 4] = ["zip", "rar", "7z", "tar"];

/// Extensions of content that can make up a game release.
const GAME_CONTENT_EXTENSIONS: [&str; 24] = [
    "exe", "msi", "iso", "bin", "cue", "img", "zip", "rar", "7z", "001", "dll", "pak", "dat",
    "bik", "ogg", "wav", "upk", "uasset", "assets", "resource", "big", "pck", "esm", "cab",
];

/// A file of a torrent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    /// Index of the file in the torrent (used to change its priority).
    pub index: usize,
    /// Path inside the torrent, `/` separated.
    pub path: String,
    pub size: i64,
}

/// Result of the file list rules.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileCheck {
    pub findings: Vec<RiskFlag>,
    /// Indexes of the files excluded from the download.
    pub excluded: Vec<usize>,
    /// Paths of the excluded files.
    pub excluded_paths: Vec<String>,
    /// Note giving the password of an archive (path in the torrent): the release is
    /// probably a password-protected archive. Not a finding: the download continues and
    /// the release is labelled "Protected".
    pub password_note: Option<String>,
}

impl FileCheck {
    /// Every file was excluded: nothing would be downloaded.
    pub fn excludes_everything(&self, file_count: usize) -> bool {
        file_count > 0 && self.excluded.len() >= file_count
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Lower-case extensions of a file name, last first (`setup.pdf.exe` → `["exe", "pdf"]`).
fn extensions(name: &str) -> Vec<String> {
    let mut parts: Vec<String> = name
        .split('.')
        .skip(1)
        .map(str::to_ascii_lowercase)
        .collect();
    parts.reverse();
    parts
}

fn is_archive(name: &str) -> bool {
    let exts = extensions(name);
    let Some(last) = exts.first() else {
        return false;
    };
    ARCHIVE_EXTENSIONS.contains(&last.as_str())
        || (last.len() == 3 && last.chars().all(|c| c.is_ascii_digit()))
        || (last.starts_with('r')
            && last.len() == 3
            && last[1..].chars().all(|c| c.is_ascii_digit()))
}

/// Text file, Internet shortcut or web page whose name speaks of a password.
fn looks_like_password_note(name: &str) -> bool {
    let lower = name.to_lowercase();
    let note = lower.ends_with(".txt")
        || lower.ends_with(".url")
        || lower.ends_with(".html")
        || lower.ends_with(".htm");
    note && [
        "password",
        "passwd",
        "pass",
        "pwd",
        "mdp",
        "mot de passe",
        "motdepasse",
        "contraseña",
        "passwort",
        "senha",
        "unlock",
        "key",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

/// Files that accompany a release without being part of it.
fn is_side_file(name: &str) -> bool {
    extensions(name).first().is_some_and(|last| {
        [
            "nfo", "sfv", "md5", "jpg", "jpeg", "png", "url", "txt", "html", "htm",
        ]
        .contains(&last.as_str())
    })
}

/// Applies the rules to the file list.
pub fn check_files(files: &[FileEntry]) -> FileCheck {
    fn exclude(check: &mut FileCheck, file: &FileEntry) {
        if !check.excluded.contains(&file.index) {
            check.excluded.push(file.index);
            check.excluded_paths.push(file.path.clone());
        }
    }

    let mut check = FileCheck::default();

    for file in files {
        let name = file_name(&file.path);
        let exts = extensions(name);
        let Some(last) = exts.first() else {
            continue;
        };

        // Double extension: "setup.pdf.exe", "readme.txt.lnk".
        if exts.len() >= 2
            && EXECUTABLE_EXTENSIONS.contains(&last.as_str())
            && DECOY_EXTENSIONS.contains(&exts[1].as_str())
        {
            check.findings.push(RiskFlag::new(
                "double_extension",
                Severity::Critical,
                json!({ "path": file.path }),
            ));
            exclude(&mut check, file);
            continue;
        }

        if DANGEROUS_EXTENSIONS.contains(&last.as_str()) {
            check.findings.push(RiskFlag::new(
                "dangerous_extension",
                Severity::High,
                json!({ "path": file.path, "extension": last }),
            ));
            exclude(&mut check, file);
        }
    }

    // A lone (possibly multi-part) archive shipped with a "password" note: probably a
    // password-protected archive. Such releases are often fakes, but the user decides:
    // the release is labelled, not blocked.
    let archives = files
        .iter()
        .filter(|f| is_archive(file_name(&f.path)))
        .count();
    let note = files
        .iter()
        .find(|f| looks_like_password_note(file_name(&f.path)));
    let others = files
        .iter()
        .filter(|f| {
            let name = file_name(&f.path);
            !is_archive(name) && !looks_like_password_note(name) && !is_side_file(name)
        })
        .count();
    if archives > 0 && others == 0 {
        check.password_note = note.map(|note| note.path.clone());
    }

    // Nothing that can be an installer or game data.
    let has_content = files.iter().any(|file| {
        let name = file_name(&file.path);
        !check.excluded.contains(&file.index)
            && extensions(name).first().is_some_and(|ext| {
                GAME_CONTENT_EXTENSIONS.contains(&ext.as_str()) || is_archive(name)
            })
    });
    if !files.is_empty() && !has_content {
        check
            .findings
            .push(RiskFlag::new("no_game_content", Severity::High, json!({})));
    }

    check
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[(&str, i64)]) -> Vec<FileEntry> {
        paths
            .iter()
            .enumerate()
            .map(|(index, (path, size))| FileEntry {
                index,
                path: (*path).to_owned(),
                size: *size,
            })
            .collect()
    }

    fn codes(check: &FileCheck) -> Vec<&str> {
        check.findings.iter().map(|f| f.code.as_str()).collect()
    }

    #[test]
    fn clean_release() {
        let check = check_files(&files(&[
            ("Game/setup.exe", 5_000_000),
            ("Game/setup-1.bin", 4_000_000_000),
            ("Game/readme.nfo", 2_000),
        ]));
        assert!(check.findings.is_empty());
        assert!(check.excluded.is_empty());
    }

    #[test]
    fn dangerous_extensions_are_excluded() {
        let check = check_files(&files(&[
            ("Game/setup.exe", 5_000_000),
            ("Game/data.bin", 4_000_000_000),
            ("Game/Click here.lnk", 1_000),
            ("Game/install.bat", 100),
            ("Game/update.PS1", 100),
        ]));
        assert_eq!(codes(&check), ["dangerous_extension"; 3]);
        assert_eq!(check.excluded, [2, 3, 4]);
        assert_eq!(check.findings[2].params["extension"], "ps1");
    }

    #[test]
    fn double_extensions_are_critical() {
        let check = check_files(&files(&[
            ("Game/Game.iso", 4_000_000_000),
            ("Game/manual.pdf.exe", 300_000),
            ("Game/readme.txt.scr", 300_000),
        ]));
        assert_eq!(codes(&check), ["double_extension", "double_extension"]);
        assert_eq!(
            check.findings.iter().map(|flag| flag.severity).max(),
            Some(Severity::Critical)
        );
        assert_eq!(check.excluded, [1, 2]);
    }

    #[test]
    fn versions_are_not_double_extensions() {
        let check = check_files(&files(&[
            ("Game/game.v1.2.exe", 100_000_000),
            ("Game/setup.part1.exe", 1_000),
        ]));
        assert!(check.findings.is_empty());
    }

    #[test]
    fn password_notes_label_the_release() {
        // Probably protected: no finding, nothing excluded, the note is kept.
        let check = check_files(&files(&[
            ("Game.rar", 30_000_000),
            ("PASSWORD.txt", 50),
            ("game.nfo", 50),
        ]));
        assert!(check.findings.is_empty() && check.excluded.is_empty());
        assert_eq!(check.password_note.as_deref(), Some("PASSWORD.txt"));
        let multipart = check_files(&files(&[
            ("Game.part1.rar", 30_000_000),
            ("Game.part2.rar", 30_000_000),
            ("mot de passe.txt", 50),
            ("cover.jpg", 50),
        ]));
        assert_eq!(multipart.password_note.as_deref(), Some("mot de passe.txt"));
        let unlock = check_files(&files(&[("Game.7z", 30_000_000), ("Unlock here.url", 50)]));
        assert_eq!(unlock.password_note.as_deref(), Some("Unlock here.url"));
        // Without a password word, or beside game files: nothing.
        let readme = check_files(&files(&[("Game.rar", 30_000_000), ("readme.txt", 50)]));
        assert_eq!(readme.password_note, None);
        let game = check_files(&files(&[
            ("Game/data.pak", 30_000_000),
            ("Game/game.exe", 3_000_000),
            ("Game/extras.zip", 3_000),
            ("Game/password.txt", 50),
        ]));
        assert_eq!(game.password_note, None);
    }

    #[test]
    fn no_game_content() {
        let check = check_files(&files(&[("Game.lnk", 1_000), ("readme.txt", 10)]));
        assert_eq!(codes(&check), ["dangerous_extension", "no_game_content"]);
        assert!(!check.excludes_everything(2));
        let all = check_files(&files(&[("Game.lnk", 1_000)]));
        assert!(all.excludes_everything(1));
    }

    #[test]
    fn split_archives_count_as_content() {
        let check = check_files(&files(&[
            ("Game.7z.001", 1_000_000),
            ("Game.7z.002", 1_000_000),
        ]));
        assert!(check.findings.is_empty());
        let rar = check_files(&files(&[("game.r00", 1_000_000), ("game.rar", 1_000_000)]));
        assert!(rar.findings.is_empty());
    }
}
