//! Detection of the release type.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// How a release is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallerKind {
    InnoSetup,
    Nsis,
    Msi,
    /// Other Windows installer executable (run interactively).
    OtherInstaller,
    Zip,
    SevenZip,
    Rar,
    Iso,
    /// Game already installed: the folder is copied.
    Portable,
}

impl InstallerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            InstallerKind::InnoSetup => "inno_setup",
            InstallerKind::Nsis => "nsis",
            InstallerKind::Msi => "msi",
            InstallerKind::OtherInstaller => "other_installer",
            InstallerKind::Zip => "zip",
            InstallerKind::SevenZip => "seven_zip",
            InstallerKind::Rar => "rar",
            InstallerKind::Iso => "iso",
            InstallerKind::Portable => "portable",
        }
    }

    pub fn is_archive(self) -> bool {
        matches!(
            self,
            InstallerKind::Zip | InstallerKind::SevenZip | InstallerKind::Rar
        )
    }

    /// A setup program runs (and may start the game when it ends).
    pub fn is_installer(self) -> bool {
        matches!(
            self,
            InstallerKind::InnoSetup
                | InstallerKind::Nsis
                | InstallerKind::Msi
                | InstallerKind::OtherInstaller
        )
    }
}

/// The detected release: its kind and the file (or folder) to process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detected {
    pub kind: InstallerKind,
    pub entry: PathBuf,
}

/// Bytes read from the start of an executable to recognise its installer engine.
const SNIFF_BYTES: usize = 8 * 1024 * 1024;

fn read_prefix(path: &Path, length: usize) -> Vec<u8> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let mut buffer = Vec::with_capacity(length.min(1024 * 1024));
    let _ = file.take(length as u64).read_to_end(&mut buffer);
    buffer
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

/// Recognises the installer engine of an executable from its content.
pub fn installer_engine(data: &[u8]) -> Option<InstallerKind> {
    if !data.starts_with(b"MZ") {
        return None;
    }
    if contains(data, b"Inno Setup") || contains(data, b"JR.Inno.Setup") {
        Some(InstallerKind::InnoSetup)
    } else if contains(data, b"NullsoftInst") || contains(data, b"Nullsoft.NSIS") {
        Some(InstallerKind::Nsis)
    } else {
        None
    }
}

/// Kind of a single file, from its name and first bytes.
pub fn file_kind(path: &Path) -> Option<InstallerKind> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    let header = read_prefix(path, 8);
    if name.ends_with(".iso") {
        return Some(InstallerKind::Iso);
    }
    if name.ends_with(".msi") {
        return Some(InstallerKind::Msi);
    }
    // By name only: many game data formats are ZIP files (`.pk3`, `.jar`, some `.pak`).
    if name.ends_with(".zip") || is_split_part(&name, "zip") {
        return Some(InstallerKind::Zip);
    }
    if header.starts_with(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]) || is_split_part(&name, "7z") {
        return Some(InstallerKind::SevenZip);
    }
    if header.starts_with(b"Rar!\x1A\x07") {
        return Some(InstallerKind::Rar);
    }
    if name.ends_with(".exe") {
        // the settings program of a DOS game is also called `SETUP.EXE`
        if crate::executables::is_dos_program(path) {
            return None;
        }
        let data = read_prefix(path, SNIFF_BYTES);
        return Some(installer_engine(&data).unwrap_or(InstallerKind::OtherInstaller));
    }
    None
}

/// `game.7z.001`, `game.zip.001`.
fn is_split_part(name: &str, kind: &str) -> bool {
    name.contains(&format!(".{kind}."))
        && name
            .rsplit('.')
            .next()
            .is_some_and(|ext| ext.len() == 3 && ext.chars().all(|c| c.is_ascii_digit()))
}

/// First volume of a multi-volume archive, or the archive itself.
pub fn is_first_volume(name: &str) -> bool {
    let lower = name.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    let numeric_ext = ext.len() == 3 && ext.chars().all(|c| c.is_ascii_digit());
    if numeric_ext {
        // game.7z.001, game.7z.002…
        return ext == "001";
    }
    if ext.len() == 3 && ext.starts_with('r') && ext[1..].chars().all(|c| c.is_ascii_digit()) {
        // Old RAR naming: game.rar, game.r00, game.r01…
        return false;
    }
    if let Some(index) = lower.rfind(".part") {
        let number: String = lower[index + 5..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(number) = number.parse::<u32>() {
            return number == 1;
        }
    }
    true
}

/// Executable names that are never the installer of the game.
const NOT_INSTALLERS: [&str; 14] = [
    "vc_redist",
    "vcredist",
    "dxsetup",
    "dxwebsetup",
    "directx",
    "dotnet",
    "ndp",
    "physx",
    "oalinst",
    "ue4prereq",
    "ue5prereq",
    "unins",
    "crash",
    "quicksfv",
];

fn looks_like_main_installer(name: &str) -> bool {
    let lower = name.to_lowercase();
    !NOT_INSTALLERS.iter().any(|word| lower.contains(word))
}

/// Folder levels searched for installers, disc images and archives: a `setup.exe` deep in
/// a bonus folder is not the installer of the game.
const SETUP_DEPTH: usize = 3;

/// Folder levels searched for the program of a game that only needs to be copied (Unreal
/// games keep it in `Game\Binaries\Win64`).
const PORTABLE_DEPTH: usize = 6;

/// Folders that never hold the installer or the archive of the game.
const NOT_CANDIDATE_FOLDERS: [&str; 14] = [
    "_redist",
    "_commonredist",
    "redist",
    "directx",
    "vcredist",
    "bonus",
    "extras",
    "soundtrack",
    "ost",
    "artbook",
    "manual",
    "docs",
    "__installer",
    "support",
];

/// Whether `path` is inside one of the [`NOT_CANDIDATE_FOLDERS`] of `root`.
pub(crate) fn in_not_candidate_folder(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    relative.parent().is_some_and(|parent| {
        parent.components().any(|component| {
            let name = component.as_os_str().to_string_lossy().to_lowercase();
            NOT_CANDIDATE_FOLDERS.contains(&name.as_str())
        })
    })
}

fn is_program(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
}

/// Volume or archive file (`game.rar`, `game.r00`, `game.part2.rar`, `game.7z.002`).
fn is_archive_part(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let extension = name.rsplit('.').next().unwrap_or("");
    let digits = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
    ["rar", "zip", "7z"].contains(&extension)
        || (extension.len() == 3 && digits(extension))
        || (extension.len() == 3 && extension.starts_with('r') && digits(&extension[1..]))
}

/// How an archive sits in the download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchivePlace {
    /// Alone in its folder, or with other volumes or side files only: the content of the
    /// release.
    Main,
    /// With other files, but no program of the game around it.
    Uncertain,
    /// In the folder of the game (or below a folder holding it): a file of the game.
    GameFile,
}

fn archive_place(root: &Path, archive: &Path, files: &[(PathBuf, usize)]) -> ArchivePlace {
    let Some(folder) = archive.parent() else {
        return ArchivePlace::Uncertain;
    };
    let game_program_in = |dir: &Path| {
        files.iter().any(|(path, _)| {
            path.parent() == Some(dir)
                && is_program(path)
                && path
                    .strip_prefix(root)
                    .is_ok_and(|relative| !crate::executables::is_excluded(relative))
        })
    };
    if folder
        .ancestors()
        .take_while(|dir| dir.starts_with(root))
        .any(game_program_in)
    {
        return ArchivePlace::GameFile;
    }
    let only_parts_and_side_files = files
        .iter()
        .filter(|(path, _)| path.parent() == Some(folder) && path != archive)
        .all(|(path, _)| is_archive_part(path) || crate::fsops::is_side_file(path));
    if only_parts_and_side_files {
        ArchivePlace::Main
    } else {
        ArchivePlace::Uncertain
    }
}

/// Detects how to install the content of a download (a file or a folder), ignoring the
/// `excluded` files: the first of the [`candidates`].
pub fn detect(content: &Path, excluded: &[PathBuf]) -> Option<Detected> {
    candidates(content, excluded).into_iter().next()
}

/// The ways to install the content of a download, best first: an installer, a disc image,
/// an archive holding the release, the game itself (portable), then an archive whose role
/// is uncertain. The installation tries the next one when an archive gives nothing to
/// install.
///
/// Installers and archives are only searched 3 levels deep, outside the folders of
/// redistributables and bonus content. An archive next to a program of the game is a
/// file of the game (cache, mod data, bonus), never the release.
pub fn candidates(content: &Path, excluded: &[PathBuf]) -> Vec<Detected> {
    candidates_named(content, excluded, &["setup", "install"])
}

/// The [`candidates`], where a setup program of an unknown engine is recognised by the
/// start of its name.
pub(crate) fn candidates_named(
    content: &Path,
    excluded: &[PathBuf],
    setup_names: &[&str],
) -> Vec<Detected> {
    if content.is_file() {
        return file_kind(content)
            .map(|kind| Detected {
                kind,
                entry: content.to_path_buf(),
            })
            .into_iter()
            .collect();
    }
    let all = crate::fsops::list_files(content, PORTABLE_DEPTH, excluded);
    let setup_files: Vec<&(PathBuf, usize)> = all
        .iter()
        .filter(|(path, depth)| *depth <= SETUP_DEPTH && !in_not_candidate_folder(content, path))
        .collect();
    let mut found = Vec::new();

    // 1. Installers, shallowest first; Inno Setup and NSIS preferred over unknown ones.
    let mut installers: Vec<(InstallerKind, &PathBuf, usize)> = setup_files
        .iter()
        .filter(|(path, _)| {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            (name.ends_with(".exe") || name.ends_with(".msi")) && looks_like_main_installer(&name)
        })
        .filter_map(|(path, depth)| {
            let kind = file_kind(path)?;
            let name = path.file_name()?.to_string_lossy().to_lowercase();
            let named_setup = setup_names.iter().any(|start| name.starts_with(start));
            match kind {
                InstallerKind::InnoSetup | InstallerKind::Nsis | InstallerKind::Msi => {
                    Some((kind, path, *depth))
                }
                InstallerKind::OtherInstaller if named_setup => Some((kind, path, *depth)),
                _ => None,
            }
        })
        .collect();
    installers
        .sort_by_key(|(kind, _, depth)| (*depth, matches!(kind, InstallerKind::OtherInstaller)));
    if let Some((kind, path, _)) = installers.first() {
        found.push(Detected {
            kind: *kind,
            entry: (*path).clone(),
        });
    }

    // 2. Disc images.
    if let Some((path, _)) = setup_files
        .iter()
        .find(|(path, _)| file_kind(path) == Some(InstallerKind::Iso))
    {
        found.push(Detected {
            kind: InstallerKind::Iso,
            entry: path.clone(),
        });
    }

    // 3. Archives holding the release (first volume of multi-part archives).
    let archives: Vec<(Detected, ArchivePlace)> = setup_files
        .iter()
        .filter(|(path, _)| {
            path.file_name()
                .is_some_and(|name| is_first_volume(&name.to_string_lossy()))
        })
        .filter_map(|(path, _)| {
            let kind = file_kind(path).filter(|kind| kind.is_archive())?;
            let place = archive_place(content, path, &all);
            (place != ArchivePlace::GameFile).then(|| {
                (
                    Detected {
                        kind,
                        entry: path.clone(),
                    },
                    place,
                )
            })
        })
        .collect();
    let (main, uncertain): (Vec<_>, Vec<_>) = archives
        .into_iter()
        .partition(|(_, place)| *place == ArchivePlace::Main);
    found.extend(main.into_iter().map(|(detected, _)| detected));

    // 4. A game that only needs to be copied.
    if all.iter().any(|(path, _)| is_program(path)) {
        found.push(Detected {
            kind: InstallerKind::Portable,
            entry: content.to_path_buf(),
        });
    }

    // 5. Archives next to other files, without a program of the game around them.
    found.extend(uncertain.into_iter().map(|(detected, _)| detected));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("gd-detect-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, relative: &str, content: &[u8]) -> PathBuf {
            let path = self.0.join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&path, content).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn installers_and_archives() {
        assert!(InstallerKind::InnoSetup.is_installer());
        assert!(InstallerKind::OtherInstaller.is_installer());
        assert!(!InstallerKind::Zip.is_installer());
        assert!(!InstallerKind::Portable.is_installer());
        assert!(InstallerKind::Rar.is_archive());
        assert!(!InstallerKind::Msi.is_archive());
    }

    #[test]
    fn installer_engines() {
        assert_eq!(
            installer_engine(b"MZ....Inno Setup Setup Data"),
            Some(InstallerKind::InnoSetup)
        );
        assert_eq!(
            installer_engine(b"MZ....\xEF\xBE\xAD\xDENullsoftInst"),
            Some(InstallerKind::Nsis)
        );
        assert_eq!(installer_engine(b"MZ plain program"), None);
        assert_eq!(installer_engine(b"PK\x03\x04 Inno Setup"), None);
    }

    #[test]
    fn volumes() {
        assert!(is_first_volume("game.part1.rar"));
        assert!(is_first_volume("game.part01.rar"));
        assert!(!is_first_volume("game.part2.rar"));
        assert!(is_first_volume("game.rar"));
        assert!(!is_first_volume("game.r00"));
        assert!(is_first_volume("game.7z.001"));
        assert!(!is_first_volume("game.7z.002"));
        assert!(is_first_volume("game.zip"));
    }

    #[test]
    fn prefers_installers() {
        let dir = TempDir::new("installer");
        dir.file("Game/setup.exe", b"MZ Inno Setup");
        dir.file("Game/setup-1.bin", b"data");
        dir.file("Game/_Redist/vc_redist.x64.exe", b"MZ Inno Setup");
        let detected = detect(&dir.0, &[]).unwrap();
        assert_eq!(detected.kind, InstallerKind::InnoSetup);
        assert!(detected.entry.ends_with("setup.exe"));
    }

    #[test]
    fn detects_isos_and_archives() {
        let iso = TempDir::new("iso");
        iso.file("Release/game.iso", b"CD001");
        iso.file("Release/game.nfo", b"info");
        assert_eq!(
            detect(&iso.0, &[]).map(|d| d.kind),
            Some(InstallerKind::Iso)
        );

        let rar = TempDir::new("rar");
        rar.file("Release/game.part2.rar", b"Rar!\x1A\x07\x01\x00");
        rar.file("Release/game.part1.rar", b"Rar!\x1A\x07\x01\x00");
        let detected = detect(&rar.0, &[]).unwrap();
        assert_eq!(detected.kind, InstallerKind::Rar);
        assert!(detected.entry.ends_with("game.part1.rar"));

        let seven = TempDir::new("7z");
        seven.file("game.7z.002", b"");
        seven.file("game.7z.001", &[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]);
        assert_eq!(
            detect(&seven.0, &[]).map(|d| d.kind),
            Some(InstallerKind::SevenZip)
        );
    }

    #[test]
    fn detects_portable_games() {
        let dir = TempDir::new("portable");
        dir.file("Game/Game.exe", b"MZ program");
        dir.file("Game/data.pak", b"data");
        let detected = detect(&dir.0, &[]).unwrap();
        assert_eq!(detected.kind, InstallerKind::Portable);
        assert_eq!(detected.entry, dir.0);
    }

    #[test]
    fn ignores_excluded_files() {
        let dir = TempDir::new("excluded");
        let setup = dir.file("Game/setup.exe", b"MZ Inno Setup");
        dir.file("Game/data.pak", b"data");
        assert_eq!(detect(&dir.0, &[setup]), None);
    }

    fn kinds(dir: &TempDir) -> Vec<InstallerKind> {
        candidates(&dir.0, &[])
            .into_iter()
            .map(|detected| detected.kind)
            .collect()
    }

    #[test]
    fn archives_in_the_folder_of_a_game_are_game_files() {
        // Hollow Knight v1.5.78 (GOG), once its RAR archive is extracted.
        let dir = TempDir::new("hollow");
        dir.file("Hollow.Knight.v1.5.78/Visit us.url", b"[InternetShortcut]");
        dir.file("Hollow.Knight.v1.5.78/README.txt", b"downloaded from");
        let game = "Hollow.Knight.v1.5.78/Hollow.Knight.v1.5.78";
        dir.file(&format!("{game}/Hollow Knight.exe"), b"MZ program");
        dir.file(&format!("{game}/UnityPlayer.dll"), b"MZ");
        dir.file(&format!("{game}/UnityCrashHandler64.exe"), b"MZ");
        dir.file(&format!("{game}/Hollow Knight_Data/level0"), b"data");
        dir.file(&format!("{game}/webcache.zip"), b"PK\x03\x04cache");
        dir.file(
            &format!("{game}/_Redist/vcredist_x64.exe"),
            b"MZ Inno Setup",
        );
        dir.file(&format!("{game}/Bonus/artbook.zip"), b"PK\x03\x04art");
        assert_eq!(kinds(&dir), vec![InstallerKind::Portable]);
    }

    #[test]
    fn an_archive_with_side_files_is_the_release() {
        let dir = TempDir::new("side-files");
        dir.file("Game-GROUP/game.zip", b"PK\x03\x04");
        dir.file("Game-GROUP/game.nfo", b"info");
        dir.file("Game-GROUP/cover.jpg", b"jpg");
        assert_eq!(kinds(&dir), vec![InstallerKind::Zip]);

        let volumes = TempDir::new("volumes");
        volumes.file("game.7z.001", &[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]);
        volumes.file("game.7z.002", b"");
        volumes.file("Download faster.url", b"[InternetShortcut]");
        assert_eq!(kinds(&volumes), vec![InstallerKind::SevenZip]);
    }

    #[test]
    fn zip_files_are_recognised_by_their_name() {
        let dir = TempDir::new("pk3");
        dir.file("Quake/quake.exe", b"MZ program");
        dir.file("Quake/id1/pak0.pk3", b"PK\x03\x04");
        assert_eq!(file_kind(&dir.0.join("Quake/id1/pak0.pk3")), None);
        assert_eq!(kinds(&dir), vec![InstallerKind::Portable]);
    }

    #[test]
    fn an_uncertain_archive_comes_after_the_game() {
        let dir = TempDir::new("uncertain");
        dir.file("game.zip", b"PK\x03\x04");
        dir.file("data.bin", b"data");
        dir.file("Crack/game.exe", b"MZ program");
        assert_eq!(
            kinds(&dir),
            vec![InstallerKind::Portable, InstallerKind::Zip]
        );
    }

    #[test]
    fn deep_programs_are_portable_games() {
        // Unreal: the real program is 4 levels deep.
        let dir = TempDir::new("unreal");
        dir.file(
            "Game/Game/Binaries/Win64/Game-Win64-Shipping.exe",
            b"MZ program",
        );
        dir.file("Game/Engine/Binaries/ThirdParty/x.dll", b"MZ");
        assert_eq!(kinds(&dir), vec![InstallerKind::Portable]);
        // An installer that deep is not the installer of the game.
        let deep = TempDir::new("deep-setup");
        deep.file("a/b/c/d/setup.exe", b"MZ Inno Setup");
        assert_eq!(kinds(&deep), vec![InstallerKind::Portable]);
    }

    #[test]
    fn archive_parts() {
        for name in [
            "game.rar",
            "game.r00",
            "game.part2.rar",
            "game.7z.002",
            "game.zip",
        ] {
            assert!(is_archive_part(Path::new(name)), "{name}");
        }
        for name in ["game.exe", "data.pak", "readme.txt"] {
            assert!(!is_archive_part(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn nothing_to_install() {
        let dir = TempDir::new("nothing");
        dir.file("readme.txt", b"hello");
        assert_eq!(detect(&dir.0, &[]), None);
        let file = dir.file("single.msi", b"msi");
        assert_eq!(detect(&file, &[]).map(|d| d.kind), Some(InstallerKind::Msi));
    }
}
