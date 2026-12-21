//! Checks on the games folder, ported from cinearr's `CheckFolders` (after Radarr's path
//! validators). A wrong folder would make the analysis read the whole disk, the downloads in
//! progress or the data of GameDweller.

use std::path::{Component, Path, PathBuf};

use thiserror::Error;

use crate::settings::{PathMapping, map_local_path};

/// Why a games folder is refused. The interface translates the code and gives a valid
/// example (`D:\Jeux`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FolderError {
    #[error("the path contains an unreadable character ({0}): choose the folder again")]
    Unreadable(String),
    #[error("give a full path, for example D:\\Jeux")]
    Relative(String),
    #[error("{0} is the root of the system disk: choose a folder in it")]
    SystemDrive(String),
    #[error("{0} is a system folder")]
    SystemFolder(String),
    #[error("{0} holds much more than games: choose a folder in it")]
    TooBroad(String),
    #[error("{0} contains the data of GameDweller or is inside it")]
    DataFolder(String),
    #[error("{0} is the folder of the GameDweller program")]
    ProgramFolder(String),
    #[error(
        "the torrent client downloads into {0}: the games folder must neither contain the downloads nor be inside them"
    )]
    Downloads(String),
    #[error("{0} is the games folder or contains it: it is never deleted")]
    GamesFolder(String),
    #[error("{0} is not inside the download folder of its torrent: it is not deleted")]
    OutsideDownload(String),
}

impl FolderError {
    pub fn code(&self) -> &'static str {
        match self {
            FolderError::Unreadable(_) => "folder.unreadable",
            FolderError::Relative(_) => "folder.relative",
            FolderError::SystemDrive(_) => "folder.system_drive",
            FolderError::SystemFolder(_) => "folder.system_folder",
            FolderError::TooBroad(_) => "folder.too_broad",
            FolderError::DataFolder(_) => "folder.data_folder",
            FolderError::ProgramFolder(_) => "folder.program_folder",
            FolderError::Downloads(_) => "folder.downloads",
            FolderError::GamesFolder(_) => "folder.games_folder",
            FolderError::OutsideDownload(_) => "folder.outside_download",
        }
    }

    /// The path concerned, inserted into the translated message.
    pub fn detail(&self) -> String {
        match self {
            FolderError::Unreadable(path)
            | FolderError::Relative(path)
            | FolderError::SystemDrive(path)
            | FolderError::SystemFolder(path)
            | FolderError::TooBroad(path)
            | FolderError::DataFolder(path)
            | FolderError::ProgramFolder(path)
            | FolderError::Downloads(path)
            | FolderError::GamesFolder(path)
            | FolderError::OutsideDownload(path) => path.clone(),
        }
    }
}

/// Folders the games folder is compared with.
#[derive(Debug, Clone, Default)]
pub struct FolderContext {
    /// Never accepted, nor anything inside them (`%SystemRoot%`, `%ProgramFiles%`…).
    pub system_folders: Vec<PathBuf>,
    /// Refused as such, their subfolders are accepted (the user folder and its parent).
    pub exact_folders: Vec<PathBuf>,
    /// Root of the disk that holds the system (`C:\`).
    pub system_drive: Option<PathBuf>,
    /// Data folder of GameDweller.
    pub data_dir: Option<PathBuf>,
    /// Folder of the GameDweller program.
    pub program_dir: Option<PathBuf>,
    /// Download folder of the torrent client, as the client sees it.
    pub downloads: Option<String>,
    pub path_mappings: Vec<PathMapping>,
}

impl FolderContext {
    /// Context of this computer.
    pub fn from_environment(
        data_dir: Option<PathBuf>,
        downloads: Option<String>,
        path_mappings: Vec<PathMapping>,
    ) -> Self {
        let variables: &[&str] = if cfg!(windows) {
            &[
                "SystemRoot",
                "windir",
                "ProgramFiles",
                "ProgramFiles(x86)",
                "ProgramW6432",
                "ProgramData",
            ]
        } else {
            &[]
        };
        let mut system_folders: Vec<PathBuf> = variables
            .iter()
            .filter_map(std::env::var_os)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .collect();
        if !cfg!(windows) {
            system_folders.extend(
                [
                    "/bin", "/boot", "/dev", "/etc", "/lib", "/proc", "/sbin", "/sys", "/usr",
                ]
                .iter()
                .map(PathBuf::from),
            );
        }
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let mut exact_folders = Vec::new();
        if let Some(home) = home {
            if let Some(parent) = home.parent() {
                exact_folders.push(parent.to_path_buf());
            }
            exact_folders.push(home);
        }
        let system_drive = if cfg!(windows) {
            let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned());
            Some(PathBuf::from(format!("{drive}\\")))
        } else {
            Some(PathBuf::from("/"))
        };
        Self {
            system_folders,
            exact_folders,
            system_drive,
            data_dir,
            program_dir: std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_path_buf)),
            downloads,
            path_mappings,
        }
    }
}

/// Removes the `\\?\` prefix added by `canonicalize` on Windows.
fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path
}

/// Resolves the links of a path through its nearest existing parent (the folder may not
/// exist yet).
pub fn real_path(path: &Path) -> PathBuf {
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        if let Ok(resolved) = std::fs::canonicalize(&current) {
            let mut result = plain(resolved);
            for part in missing.iter().rev() {
                result.push(part);
            }
            return result;
        }
        match (current.file_name(), current.parent()) {
            (Some(name), Some(parent)) => {
                missing.push(name.to_os_string());
                current = parent.to_path_buf();
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Comparable form of a path: normal components, without case on Windows.
fn key(path: &Path) -> Vec<String> {
    path.components()
        .filter(|component| !matches!(component, Component::CurDir))
        .map(|component| {
            let text = component.as_os_str().to_string_lossy().into_owned();
            let text = text.trim_end_matches(['\\', '/']).to_owned();
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text
            }
        })
        .filter(|text| !text.is_empty())
        .collect()
}

/// Whether two paths name the same folder.
pub fn same_path(a: &Path, b: &Path) -> bool {
    key(a) == key(b)
}

/// Whether `path` is `parent` or inside it.
pub fn within(path: &Path, parent: &Path) -> bool {
    let path = key(path);
    let parent = key(parent);
    !parent.is_empty() && path.len() >= parent.len() && path[..parent.len()] == parent[..]
}

/// Refuses a path that cannot be read, that is not absolute or that goes up with `..`
/// (resolved only for folders that exist, so it could leave the folders it is compared
/// with).
fn absolute(text: &str) -> Result<&Path, FolderError> {
    check_download_folder(text)?;
    let given = Path::new(text);
    if text.is_empty()
        || !given.is_absolute()
        || given
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(FolderError::Relative(text.to_owned()));
    }
    Ok(given)
}

/// Refuses the root of the system disk, the system and user folders, the data and the
/// program folders of GameDweller. `path` is `given` with its links resolved.
fn check_protected(path: &Path, given: &Path, context: &FolderContext) -> Result<(), FolderError> {
    let shown = path.display().to_string();
    if let Some(drive) = &context.system_drive
        && same_path(path, &real_path(drive))
    {
        return Err(FolderError::SystemDrive(shown));
    }
    for system in &context.system_folders {
        if within(path, &real_path(system)) || within(given, system) {
            return Err(FolderError::SystemFolder(shown));
        }
    }
    for exact in &context.exact_folders {
        if same_path(path, &real_path(exact)) {
            return Err(FolderError::TooBroad(shown));
        }
    }
    if let Some(data) = &context.data_dir {
        let data = real_path(data);
        if within(path, &data) || within(&data, path) {
            return Err(FolderError::DataFolder(shown));
        }
    }
    if let Some(program) = &context.program_dir
        && same_path(path, &real_path(program))
    {
        return Err(FolderError::ProgramFolder(shown));
    }
    Ok(())
}

/// Checks the download folder given to a torrent client. It may be on another machine, so
/// only a path that cannot be read is refused.
pub fn check_download_folder(folder: &str) -> Result<(), FolderError> {
    if folder.contains('\u{FFFD}') {
        return Err(FolderError::Unreadable(folder.to_owned()));
    }
    Ok(())
}

/// Checks a games folder. The folder may not exist yet.
pub fn check_games_folder(folder: &str, context: &FolderContext) -> Result<(), FolderError> {
    let given = absolute(folder.trim())?;
    let path = real_path(given);
    check_protected(&path, given, context)?;
    if let Some(downloads) = context
        .downloads
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        let local = map_local_path(downloads, &context.path_mappings);
        let local = Path::new(&local);
        if local.is_absolute() {
            let local = real_path(local);
            if within(&local, &path) || within(&path, &local) {
                return Err(FolderError::Downloads(local.display().to_string()));
            }
        }
    }
    Ok(())
}

/// Checks the folder of an installed game before it is deleted: the checks of a games
/// folder (system, user, data, program and download folders), and never the games folder
/// itself nor a folder that contains it or the program. Returns whether the folder is
/// inside the games folder (otherwise the user confirms the full path).
pub fn check_removal(
    folder: &Path,
    games_folder: &Path,
    context: &FolderContext,
) -> Result<bool, FolderError> {
    let path = real_path(folder);
    let games = real_path(games_folder);
    let shown = path.display().to_string();
    if folder.is_absolute() && within(&games, &path) {
        return Err(FolderError::GamesFolder(shown));
    }
    check_games_folder(&folder.display().to_string(), context)?;
    if let Some(program) = &context.program_dir
        && within(&real_path(program), &path)
    {
        return Err(FolderError::ProgramFolder(shown));
    }
    Ok(within(&path, &games))
}

/// Checks downloaded files before they are deleted by GameDweller (when the torrent client
/// cannot do it): strictly inside the download folder of their torrent (`save_path`), and
/// none of the protected folders nor a folder containing the games folder.
pub fn check_download_removal(
    content: &Path,
    save_path: &Path,
    games_folder: &Path,
    context: &FolderContext,
) -> Result<(), FolderError> {
    let given = absolute(content.to_str().unwrap_or("\u{FFFD}"))?;
    let path = real_path(given);
    let save = real_path(save_path);
    let shown = path.display().to_string();
    if !save_path.is_absolute() || !within(&path, &save) || same_path(&path, &save) {
        return Err(FolderError::OutsideDownload(shown));
    }
    if within(&real_path(games_folder), &path) {
        return Err(FolderError::GamesFolder(shown));
    }
    check_protected(&path, given, context)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gd-folders-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn context(root: &Path) -> FolderContext {
        FolderContext {
            system_folders: vec![root.join("Windows"), root.join("Program Files")],
            exact_folders: vec![root.join("Users"), root.join("Users").join("alice")],
            system_drive: root.ancestors().last().map(Path::to_path_buf),
            data_dir: Some(
                root.join("Users")
                    .join("alice")
                    .join("AppData")
                    .join("GameDweller"),
            ),
            program_dir: Some(root.join("Program Files").join("GameDweller")),
            downloads: Some(root.join("Downloads").display().to_string()),
            path_mappings: Vec::new(),
        }
    }

    fn check(path: PathBuf, context: &FolderContext) -> Result<(), FolderError> {
        check_games_folder(&path.display().to_string(), context)
    }

    #[test]
    fn valid_folders_are_accepted() {
        let root = temp("valid");
        let context = context(&root);
        assert_eq!(check(root.join("Jeux"), &context), Ok(()));
        assert_eq!(check(root.join("Jeux d’été – 日本"), &context), Ok(()));
        assert_eq!(
            check(root.join("Users").join("alice").join("Games"), &context),
            Ok(())
        );
    }

    #[test]
    fn harmful_folders_are_refused() {
        let root = temp("refused");
        let context = context(&root);
        let code = |path: PathBuf| check(path, &context).map_err(|e| e.code());
        assert_eq!(
            check_games_folder("Jeux", &context).map_err(|e| e.code()),
            Err("folder.relative")
        );
        assert_eq!(
            check_games_folder("", &context).map_err(|e| e.code()),
            Err("folder.relative")
        );
        let drive = context.system_drive.clone().unwrap();
        assert_eq!(code(drive), Err("folder.system_drive"));
        assert_eq!(code(root.join("Windows")), Err("folder.system_folder"));
        assert_eq!(
            code(root.join("Program Files").join("Jeux")),
            Err("folder.system_folder")
        );
        assert_eq!(code(root.join("Users")), Err("folder.too_broad"));
        assert_eq!(
            code(root.join("Users").join("alice")),
            Err("folder.too_broad")
        );
        let data = context.data_dir.clone().unwrap();
        assert_eq!(code(data.clone()), Err("folder.data_folder"));
        assert_eq!(code(data.join("Jeux")), Err("folder.data_folder"));
        assert_eq!(
            code(root.join("Users").join("alice").join("AppData")),
            Err("folder.data_folder")
        );
        assert_eq!(code(root.join("Downloads")), Err("folder.downloads"));
        assert_eq!(
            code(root.join("Downloads").join("Jeux")),
            Err("folder.downloads")
        );
        let with_downloads_inside = FolderContext {
            downloads: Some(root.join("Jeux").join("Torrents").display().to_string()),
            ..context.clone()
        };
        assert_eq!(
            check(root.join("Jeux"), &with_downloads_inside).map_err(|e| e.code()),
            Err("folder.downloads")
        );
        let mapped = FolderContext {
            downloads: Some("/downloads/gamedweller".into()),
            path_mappings: vec![PathMapping {
                remote: "/downloads".into(),
                local: root.join("Jeux").display().to_string(),
            }],
            ..context.clone()
        };
        assert_eq!(
            check(root.join("Jeux"), &mapped).map_err(|e| e.code()),
            Err("folder.downloads")
        );
        assert_eq!(
            check_games_folder(&format!("{}\u{FFFD}", root.display()), &context)
                .map_err(|e| e.code()),
            Err("folder.unreadable")
        );
    }

    #[test]
    fn paths_compare_by_component() {
        let a = Path::new("/data/Games");
        assert!(within(Path::new("/data/Games/Hades"), a));
        assert!(within(a, a));
        assert!(!within(Path::new("/data/Games2"), a));
        assert!(same_path(Path::new("/data/Games/"), a));
    }

    #[test]
    fn removal_stays_in_the_games_folder() {
        let root = temp("removal");
        let context = context(&root);
        let games = root.join("Jeux");
        let code = |path: PathBuf| check_removal(&path, &games, &context).map_err(|e| e.code());
        assert_eq!(code(games.join("Hollow Knight")), Ok(true));
        assert_eq!(code(root.join("Autres").join("Celeste")), Ok(false));
        assert_eq!(code(games.clone()), Err("folder.games_folder"));
        assert_eq!(code(root.clone()), Err("folder.games_folder"));
        assert_eq!(
            code(root.join("Program Files").join("Jeu")),
            Err("folder.system_folder")
        );
        assert_eq!(code(root.join("Users")), Err("folder.too_broad"));
        assert_eq!(code(root.join("Downloads")), Err("folder.downloads"));
        assert_eq!(
            code(root.join("Users").join("alice").join("AppData")),
            Err("folder.data_folder")
        );
        let program_inside = FolderContext {
            program_dir: Some(root.join("Autres").join("GameDweller")),
            ..context.clone()
        };
        assert_eq!(
            check_removal(&root.join("Autres"), &games, &program_inside).map_err(|e| e.code()),
            Err("folder.program_folder")
        );
        assert_eq!(code(PathBuf::from("Jeux")), Err("folder.relative"));
    }

    #[test]
    fn downloaded_files_are_removed_only_inside_their_folder() {
        let root = temp("download-removal");
        let context = context(&root);
        let games = root.join("Jeux");
        let torrents = root.join("Torrents");
        let code = |path: PathBuf, save: &Path| {
            check_download_removal(&path, save, &games, &context).map_err(|e| e.code())
        };
        assert_eq!(code(torrents.join("Hades-GRP"), &torrents), Ok(()));
        assert_eq!(code(torrents.join("hades.iso"), &torrents), Ok(()));
        assert_eq!(
            code(torrents.clone(), &torrents),
            Err("folder.outside_download")
        );
        assert_eq!(
            code(root.join("Autres").join("Hades-GRP"), &torrents),
            Err("folder.outside_download")
        );
        assert_eq!(
            code(torrents.join("..").join("Jeux"), &torrents),
            Err("folder.relative")
        );
        assert_eq!(
            code(root.join("Hades-GRP"), Path::new("Torrents")),
            Err("folder.outside_download")
        );
        // A client downloading into the user folder: the user folder itself is refused.
        let users = root.join("Users");
        assert_eq!(code(users.join("alice"), &users), Err("folder.too_broad"));
        assert_eq!(code(games.clone(), &root), Err("folder.games_folder"));
        assert_eq!(
            code(PathBuf::from("Hades-GRP"), &torrents),
            Err("folder.relative")
        );
    }
}
