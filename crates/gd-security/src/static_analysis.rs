//! Static analysis of a finished download. Nothing is ever executed.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;

use crate::archives::{self, ArchiveKind};
use crate::authenticode::{self, SignatureInfo, SignatureStatus};
use crate::defender::{self, DefenderOutcome};
use crate::pe::{self, PeInfo};
use crate::severity::Severity;
use crate::verdict::{Detection, Verdict};

/// PE files larger than this are only signature-checked.
const MAX_PE_ANALYSIS_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum number of executables analysed (big game folders contain thousands of DLLs).
const MAX_EXECUTABLES: usize = 300;
/// Content smaller than this cannot be a real game release.
const TINY_CONTENT_BYTES: i64 = 5 * 1024 * 1024;
const DEFENDER_TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// Extensions of documents and media: such files starting with `MZ` are disguised programs.
const DECOY_EXTENSIONS: [&str; 16] = [
    "pdf", "txt", "nfo", "doc", "docx", "rtf", "jpg", "jpeg", "png", "gif", "bmp", "mp3", "mp4",
    "avi", "mkv", "url",
];

/// What to analyse.
#[derive(Debug, Clone)]
pub struct StaticInput {
    /// File or folder of the download (`content_path`).
    pub content_path: PathBuf,
    /// Folder relative to which torrent paths are expressed (`save_path`).
    pub base_path: PathBuf,
    /// Torrent-relative paths excluded from the download.
    pub excluded: Vec<String>,
    /// Size announced by the indexer.
    pub declared_size: Option<i64>,
    /// Run Microsoft Defender.
    pub defender: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutableReport {
    pub path: String,
    pub size: i64,
    pub signature: SignatureInfo,
    pub pe: Option<PeInfo>,
    pub pe_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveReport {
    pub path: String,
    pub kind: ArchiveKind,
    pub encrypted: Option<bool>,
    pub error: Option<String>,
}

/// Report of the static analysis.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaticReport {
    pub content_path: String,
    pub files_scanned: usize,
    pub total_size: i64,
    pub executables: Vec<ExecutableReport>,
    pub archives: Vec<ArchiveReport>,
    pub defender: DefenderOutcome,
    pub detections: Vec<Detection>,
    pub verdict: Verdict,
    /// Remarks about the analysis itself (limits reached, skipped steps).
    pub notes: Vec<String>,
    pub duration_ms: u64,
}

struct FoundFile {
    path: PathBuf,
    relative: String,
    size: i64,
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Lists the files of the download, skipping excluded and incomplete files.
fn collect_files(input: &StaticInput, notes: &mut Vec<String>) -> Result<Vec<FoundFile>, String> {
    let metadata = std::fs::symlink_metadata(&input.content_path)
        .map_err(|e| format!("cannot access {}: {e}", input.content_path.display()))?;
    let mut files = Vec::new();
    let mut stack = vec![(input.content_path.clone(), metadata)];
    while let Some((path, metadata)) = stack.pop() {
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            let entries = match std::fs::read_dir(&path) {
                Ok(entries) => entries,
                Err(error) => {
                    notes.push(format!("unreadable_folder:{}: {error}", path.display()));
                    continue;
                }
            };
            for entry in entries.flatten() {
                if let Ok(metadata) = entry.metadata() {
                    stack.push((entry.path(), metadata));
                }
            }
            continue;
        }
        let relative = path
            .strip_prefix(&input.base_path)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let incomplete = relative.ends_with(".!qB") || relative.contains("/.unwanted/");
        if incomplete || input.excluded.iter().any(|excluded| excluded == &relative) {
            continue;
        }
        files.push(FoundFile {
            relative,
            size: i64::try_from(metadata.len()).unwrap_or(i64::MAX),
            path,
        });
    }
    files.sort_by(|a, b| Ord::cmp(a.relative.as_str(), b.relative.as_str()));
    Ok(files)
}

fn signature_detection(report: &ExecutableReport) -> Option<Detection> {
    let evidence = json!({ "path": report.path, "signer": report.signature.signer });
    let (rule, severity) = match report.signature.status {
        SignatureStatus::Tampered => ("signature_tampered", Severity::High),
        SignatureStatus::Revoked => ("signature_revoked", Severity::High),
        SignatureStatus::Untrusted => ("signature_untrusted", Severity::Medium),
        SignatureStatus::Expired => ("signature_expired", Severity::Info),
        SignatureStatus::Unsigned => ("unsigned_executable", Severity::Info),
        SignatureStatus::Valid | SignatureStatus::Error | SignatureStatus::NotChecked => {
            return None;
        }
    };
    Some(Detection::new(rule, "signature", severity, evidence))
}

/// Runs the analysis (blocking: call it from a worker thread).
pub fn analyze(input: &StaticInput) -> StaticReport {
    let started = Instant::now();
    let mut notes = Vec::new();
    let mut detections = Vec::new();
    let files = match collect_files(input, &mut notes) {
        Ok(files) => files,
        Err(error) => {
            return StaticReport {
                content_path: input.content_path.display().to_string(),
                files_scanned: 0,
                total_size: 0,
                executables: Vec::new(),
                archives: Vec::new(),
                defender: DefenderOutcome::Unavailable {
                    reason: "not_run".into(),
                },
                detections: Vec::new(),
                verdict: Verdict::Error,
                notes: vec![error],
                duration_ms: 0,
            };
        }
    };
    let total_size: i64 = files.iter().map(|file| file.size).sum();

    let mut executables = Vec::new();
    let mut archive_reports = Vec::new();
    for file in &files {
        let ext = extension(&file.path);
        let header = archives::read_header(&file.path, 8).unwrap_or_default();

        // Programs hidden behind a document or media extension.
        if DECOY_EXTENSIONS.contains(&ext.as_str()) && pe::is_pe_signature(&header) {
            detections.push(Detection::new(
                "disguised_executable",
                "files",
                Severity::High,
                json!({ "path": file.relative }),
            ));
        }

        let is_executable = matches!(ext.as_str(), "exe" | "dll" | "msi" | "sys")
            || (pe::is_pe_signature(&header) && !matches!(ext.as_str(), "dll" | "sys"));
        if is_executable {
            if executables.len() >= MAX_EXECUTABLES {
                if !notes.iter().any(|note| note == "executables_limit") {
                    notes.push("executables_limit".into());
                }
            } else {
                executables.push(analyze_executable(file, &ext));
            }
        }

        if let Some(kind) = archives::sniff_archive(&header) {
            // Only the first volume of a multi-part RAR archive is inspected.
            let lower = file.relative.to_ascii_lowercase();
            let later_volume = lower.contains(".part")
                && !lower.contains(".part1.")
                && !lower.contains(".part01.");
            if !later_volume {
                let (encrypted, error) = match archives::is_encrypted(&file.path, kind) {
                    Ok(encrypted) => (Some(encrypted), None),
                    Err(error) => (None, Some(error)),
                };
                match (encrypted, &error) {
                    // A protection is not a threat by itself: the release is labelled
                    // "Protected" and its content is analysed once the password is given.
                    (Some(true), _) => detections.push(Detection::new(
                        "encrypted_archive",
                        "files",
                        Severity::Info,
                        json!({ "path": file.relative, "kind": kind.as_str() }),
                    )),
                    // Not a proven protection: damaged or unexpected archive.
                    (None, Some(message)) => detections.push(Detection::new(
                        "unreadable_archive",
                        "files",
                        Severity::Medium,
                        json!({ "path": file.relative, "kind": kind.as_str(), "error": message }),
                    )),
                    _ => {}
                }
                archive_reports.push(ArchiveReport {
                    path: file.relative.clone(),
                    kind,
                    encrypted,
                    error,
                });
            }
        }
    }

    for report in &executables {
        if let Some(detection) = signature_detection(report) {
            detections.push(detection);
        }
        if let Some(pe) = &report.pe {
            if !pe.packers.is_empty() {
                detections.push(Detection::new(
                    "packed_executable",
                    "files",
                    Severity::Medium,
                    json!({ "path": report.path, "packers": pe.packers }),
                ));
            }
            if !pe.high_entropy_sections.is_empty() && pe.packers.is_empty() {
                detections.push(Detection::new(
                    "high_entropy_code",
                    "files",
                    Severity::Medium,
                    json!({ "path": report.path, "sections": pe.high_entropy_sections }),
                ));
            }
        }
    }

    // A tiny download pretending to be a game.
    if !executables.is_empty() && total_size < TINY_CONTENT_BYTES {
        detections.push(Detection::new(
            "tiny_release",
            "files",
            Severity::High,
            json!({ "size": total_size }),
        ));
    } else if let Some(declared) = input.declared_size.filter(|size| *size > 500 * 1024 * 1024)
        && total_size < declared / 20
    {
        detections.push(Detection::new(
            "size_mismatch",
            "files",
            Severity::High,
            json!({ "size": total_size, "declared": declared }),
        ));
    }

    let defender = if input.defender {
        defender::scan(&input.content_path, DEFENDER_TIMEOUT)
    } else {
        DefenderOutcome::Unavailable {
            reason: "disabled".into(),
        }
    };
    if let DefenderOutcome::Threats { names } = &defender {
        detections.push(Detection::new(
            "defender_threat",
            "antivirus",
            Severity::Critical,
            json!({ "threats": names }),
        ));
    }

    let verdict = Verdict::from_detections(&detections);
    StaticReport {
        content_path: input.content_path.display().to_string(),
        files_scanned: files.len(),
        total_size,
        executables,
        archives: archive_reports,
        defender,
        detections,
        verdict,
        notes,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    }
}

fn analyze_executable(file: &FoundFile, ext: &str) -> ExecutableReport {
    let signature = authenticode::verify(&file.path);
    let (pe, pe_error) = if ext == "msi" {
        (None, None)
    } else if u64::try_from(file.size).unwrap_or(u64::MAX) > MAX_PE_ANALYSIS_BYTES {
        (None, Some("too_large".to_owned()))
    } else {
        match std::fs::read(&file.path) {
            Ok(bytes) => match pe::analyze_pe(&bytes) {
                Ok(info) => (Some(info), None),
                Err(error) => (None, Some(error)),
            },
            Err(error) => (None, Some(error.to_string())),
        }
    };
    ExecutableReport {
        path: file.relative.clone(),
        size: file.size,
        signature,
        pe,
        pe_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("gd-static-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn input(dir: &TempDir, excluded: Vec<String>) -> StaticInput {
        StaticInput {
            content_path: dir.0.join("Game"),
            base_path: dir.0.clone(),
            excluded,
            declared_size: None,
            defender: false,
        }
    }

    fn rules(report: &StaticReport) -> Vec<&str> {
        report.detections.iter().map(|d| d.rule.as_str()).collect()
    }

    #[test]
    fn missing_content_is_an_error() {
        let dir = TempDir::new("missing");
        let report = analyze(&input(&dir, vec![]));
        assert_eq!(report.verdict, Verdict::Error);
        assert_eq!(report.notes.len(), 1);
    }

    #[test]
    fn disguised_and_tiny_releases_are_flagged() {
        let dir = TempDir::new("disguised");
        let game = dir.0.join("Game");
        std::fs::create_dir_all(game.join("docs")).unwrap();
        std::fs::write(
            game.join("docs").join("manual.pdf"),
            b"MZ\x90\x00 fake program",
        )
        .unwrap();
        std::fs::write(game.join("setup.exe"), b"MZ not really a PE").unwrap();
        std::fs::write(game.join("excluded.lnk"), b"shortcut").unwrap();
        std::fs::write(game.join("partial.bin.!qB"), b"incomplete").unwrap();
        let report = analyze(&input(&dir, vec!["Game/excluded.lnk".into()]));
        let found = rules(&report);
        assert!(found.contains(&"disguised_executable"), "{found:?}");
        assert!(found.contains(&"tiny_release"), "{found:?}");
        assert_eq!(report.verdict, Verdict::Suspicious);
        assert_eq!(report.files_scanned, 2);
        assert!(
            report
                .executables
                .iter()
                .any(|e| e.path == "Game/setup.exe" && e.pe_error.is_some())
        );
    }

    #[test]
    fn declared_size_mismatch() {
        let dir = TempDir::new("mismatch");
        let game = dir.0.join("Game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("data.bin"), vec![0u8; 6 * 1024 * 1024]).unwrap();
        let mut request = input(&dir, vec![]);
        request.declared_size = Some(50 * 1024 * 1024 * 1024);
        let report = analyze(&request);
        assert_eq!(rules(&report), ["size_mismatch"]);
    }

    #[test]
    fn protected_archives_are_information_and_damaged_ones_medium() {
        use std::io::Write;

        let dir = TempDir::new("protected");
        let game = dir.0.join("Game");
        std::fs::create_dir_all(&game).unwrap();
        let file = std::fs::File::create(game.join("game.zip")).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .with_aes_encryption(zip::AesMode::Aes256, "secret");
        writer.start_file("game.exe", options).unwrap();
        writer.write_all(&vec![3u8; 6 * 1024 * 1024]).unwrap();
        writer.finish().unwrap();
        let report = analyze(&input(&dir, vec![]));
        assert_eq!(rules(&report), ["encrypted_archive"]);
        assert_eq!(report.detections[0].severity, Severity::Info);
        assert_eq!(report.verdict, Verdict::NothingDetected);
        assert_eq!(report.archives[0].encrypted, Some(true));

        // A damaged archive is not a proven protection.
        std::fs::write(
            game.join("broken.7z"),
            [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, 0, 4],
        )
        .unwrap();
        let report = analyze(&input(&dir, vec![]));
        assert!(
            rules(&report).contains(&"unreadable_archive"),
            "{:?}",
            rules(&report)
        );
        assert_eq!(report.verdict, Verdict::Suspicious);
    }

    #[test]
    fn clean_content_has_no_detection() {
        let dir = TempDir::new("clean");
        let game = dir.0.join("Game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("data.bin"), vec![1u8; 6 * 1024 * 1024]).unwrap();
        std::fs::write(game.join("readme.txt"), b"Have fun").unwrap();
        let report = analyze(&input(&dir, vec![]));
        assert!(report.detections.is_empty());
        assert_eq!(report.verdict, Verdict::NothingDetected);
    }
}
