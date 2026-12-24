//! Removal of an installed game: the uninstaller left by its installer, then the files
//! left in its folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::detect::InstallerKind;
use crate::error::Result;
use crate::fsops::{list_tree, total_size};
use crate::platform::{self, RunOptions};
use crate::progress::{Phase, Silent};

/// Longest wait for an uninstaller.
pub const UNINSTALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Uninstaller of a game installed by a setup program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Uninstaller {
    /// `unins000.exe` of Inno Setup.
    InnoSetup(PathBuf),
    /// `uninst.exe` or `Uninstall.exe` of NSIS.
    Nsis(PathBuf),
    /// Windows Installer package, by its product code (`{…}`).
    Msi(String),
}

impl Uninstaller {
    /// The uninstaller left in `folder` by the installer that installed the game
    /// (`installer_kind` lists the installation steps, such as `zip+inno_setup`).
    pub fn find(folder: &Path, installer_kind: Option<&str>) -> Option<Self> {
        let steps: Vec<&str> = installer_kind.unwrap_or_default().split('+').collect();
        let ran = |kind: InstallerKind| steps.contains(&kind.as_str());
        if ran(InstallerKind::InnoSetup)
            && let Some(program) = program_in(folder, is_inno_uninstaller)
        {
            return Some(Uninstaller::InnoSetup(program));
        }
        if ran(InstallerKind::Nsis)
            && let Some(program) = program_in(folder, is_nsis_uninstaller)
        {
            return Some(Uninstaller::Nsis(program));
        }
        if ran(InstallerKind::Msi) {
            return msi_product_code(folder).map(Uninstaller::Msi);
        }
        None
    }

    /// Installer kind (`inno_setup`, `nsis`, `msi`).
    pub fn kind(&self) -> InstallerKind {
        match self {
            Uninstaller::InnoSetup(_) => InstallerKind::InnoSetup,
            Uninstaller::Nsis(_) => InstallerKind::Nsis,
            Uninstaller::Msi(_) => InstallerKind::Msi,
        }
    }

    /// Program and arguments of a silent uninstallation of the game in `folder`.
    pub fn command(&self, folder: &Path) -> (PathBuf, String) {
        match self {
            Uninstaller::InnoSetup(program) => (
                program.clone(),
                "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART".to_owned(),
            ),
            // `_?=` keeps the uninstaller in the folder, so that its end can be awaited
            // (otherwise it copies itself to the temporary folder and returns at once).
            // It must come last and without quotes; the folder is deleted afterwards.
            Uninstaller::Nsis(program) => (program.clone(), format!("/S _?={}", folder.display())),
            Uninstaller::Msi(product) => (
                PathBuf::from("msiexec.exe"),
                format!("/x {product} /qn /norestart"),
            ),
        }
    }

    /// Runs the uninstaller silently, with the UAC prompt when it needs administrator
    /// rights, for 10 minutes at most. Returns the exit code.
    pub fn run(&self, folder: &Path) -> Result<i64> {
        let (program, arguments) = self.command(folder);
        let options = RunOptions {
            allow_elevation: true,
            run_as_invoker: false,
            timeout: Some(UNINSTALL_TIMEOUT),
        };
        platform::run(
            &program,
            &arguments,
            folder,
            &options,
            &Silent,
            Phase::Installing,
        )
        .map(|result| result.exit_code)
    }
}

/// First program of `folder` (not its subfolders) whose lowercase name matches.
fn program_in(folder: &Path, matches: fn(&str) -> bool) -> Option<PathBuf> {
    let mut programs: Vec<PathBuf> = fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| matches(&name.to_string_lossy().to_lowercase()))
        })
        .collect();
    programs.sort();
    programs.into_iter().next()
}

/// `unins000.exe`, `unins001.exe`…
fn is_inno_uninstaller(name: &str) -> bool {
    name.strip_prefix("unins")
        .and_then(|rest| rest.strip_suffix(".exe"))
        .is_some_and(|number| number.len() == 3 && number.bytes().all(|b| b.is_ascii_digit()))
}

fn is_nsis_uninstaller(name: &str) -> bool {
    matches!(name, "uninst.exe" | "uninstall.exe")
}

/// Views of the registry: `KEY_WOW64_64KEY` and `KEY_WOW64_32KEY`.
#[cfg(windows)]
const VIEW_64: u32 = 0x0100;
#[cfg(windows)]
pub(crate) const VIEW_32: u32 = 0x0200;

/// Product code of the Windows Installer package installed in `folder`: the uninstall
/// entry (machine, 32 and 64 bits, then user) whose `InstallLocation` is the folder.
#[cfg(windows)]
fn msi_product_code(folder: &Path) -> Option<String> {
    use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    let folder = folder.display().to_string();
    let roots: [(&Key, u32); 3] = [
        (LOCAL_MACHINE, VIEW_64),
        (LOCAL_MACHINE, VIEW_32),
        (CURRENT_USER, 0),
    ];
    for (root, view) in roots {
        let Ok(entries) = root.options().read().access(view).open(UNINSTALL) else {
            continue;
        };
        let Ok(names) = entries.keys() else {
            continue;
        };
        for name in names {
            if !is_product_code(&name) {
                continue;
            }
            let Ok(entry) = entries.options().read().access(view).open(&name) else {
                continue;
            };
            if let Ok(location) = entry.get_string("InstallLocation")
                && same_folder(&location, &folder)
            {
                return Some(name);
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn msi_product_code(_folder: &Path) -> Option<String> {
    None
}

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`.
#[cfg(any(windows, test))]
fn is_product_code(name: &str) -> bool {
    name.len() == 38
        && name.starts_with('{')
        && name.ends_with('}')
        && name[1..37]
            .bytes()
            .enumerate()
            .all(|(index, byte)| match index {
                8 | 13 | 18 | 23 => byte == b'-',
                _ => byte.is_ascii_hexdigit(),
            })
}

/// Same folder, ignoring the case and a trailing separator.
#[cfg(any(windows, test))]
pub(crate) fn same_folder(a: &str, b: &str) -> bool {
    gd_common::win::path_in_folder(a, b) && gd_common::win::path_in_folder(b, a)
}

/// Size of a file, or of the files of a folder (links are not followed).
pub fn size_of(path: &Path) -> u64 {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata.len(),
        Ok(metadata) if metadata.is_dir() => total_size(&list_tree(path, &[])),
        _ => 0,
    }
}

/// Deletes a folder and everything in it (or a file), without following links. What cannot
/// be deleted (a file in use) is tried again `attempts` times, `pause` apart. Returns what
/// is left (nothing when the folder is gone).
pub fn remove_folder(folder: &Path, attempts: u32, pause: Duration) -> Vec<PathBuf> {
    let attempts = attempts.max(1);
    for attempt in 1..=attempts {
        remove_tree(folder);
        if fs::symlink_metadata(folder).is_err() {
            return Vec::new();
        }
        if attempt < attempts {
            std::thread::sleep(pause);
        }
    }
    let left: Vec<PathBuf> = list_tree(folder, &[])
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    if left.is_empty() {
        vec![folder.to_path_buf()]
    } else {
        left
    }
}

/// Removes what can be removed under `path`, going on after a failure.
fn remove_tree(path: &Path) {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };
    let kind = metadata.file_type();
    if kind.is_symlink() {
        // A link (or a junction) is removed, never what it points to.
        if fs::remove_file(path).is_err() {
            let _ = fs::remove_dir(path);
        }
        return;
    }
    if kind.is_dir() {
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                remove_tree(&entry.path());
            }
        }
        let _ = fs::remove_dir(path);
        return;
    }
    let _ = remove_file(path);
}

/// Deletes a file, even a read-only one; a missing file is not an error.
pub(crate) fn remove_file(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => match fs::symlink_metadata(path) {
            Ok(metadata) if clear_read_only(path, &metadata) => fs::remove_file(path),
            _ => Err(error),
        },
        Ok(()) => Ok(()),
    }
}

/// Windows refuses to delete a read-only file: the attribute is cleared first.
#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)] // Windows attribute, not Unix modes.
fn clear_read_only(path: &Path, metadata: &fs::Metadata) -> bool {
    let mut permissions = metadata.permissions();
    if !permissions.readonly() {
        return false;
    }
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions).is_ok()
}

#[cfg(not(windows))]
fn clear_read_only(_path: &Path, _metadata: &fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gd-uninstall-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn uninstallers_of_the_installer_are_found() {
        let folder = temp_dir("find");
        fs::write(folder.join("unins000.exe"), b"MZ").unwrap();
        fs::write(folder.join("unins000.dat"), b"").unwrap();
        fs::write(folder.join("Uninstall.exe"), b"MZ").unwrap();
        assert_eq!(
            Uninstaller::find(&folder, Some("zip+inno_setup")),
            Some(Uninstaller::InnoSetup(folder.join("unins000.exe")))
        );
        assert_eq!(
            Uninstaller::find(&folder, Some("nsis")),
            Some(Uninstaller::Nsis(folder.join("Uninstall.exe")))
        );
        // Not installed by a setup program, or no uninstaller left.
        assert_eq!(Uninstaller::find(&folder, Some("zip")), None);
        assert_eq!(Uninstaller::find(&folder, None), None);
        let empty = temp_dir("find-empty");
        assert_eq!(Uninstaller::find(&empty, Some("inno_setup")), None);
        assert!(is_inno_uninstaller("unins001.exe"));
        assert!(!is_inno_uninstaller("uninstall.exe"));
        assert!(is_product_code("{12345678-90AB-CDEF-1234-567890ABCDEF}"));
        assert!(!is_product_code("{12345678-90AB-CDEF-1234-567890ABCDEFG"));
        assert!(!is_product_code("Steam App 367520"));
        assert!(same_folder(r"D:\Games\Game\", r"d:\games\game"));
        assert!(!same_folder(r"D:\Games\Game2", r"D:\Games\Game"));
    }

    #[test]
    fn uninstallers_run_silently() {
        let folder = Path::new(r"D:\Games\My Game");
        let inno = Uninstaller::InnoSetup(folder.join("unins000.exe"));
        assert_eq!(
            inno.command(folder),
            (
                folder.join("unins000.exe"),
                "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART".to_owned()
            )
        );
        let nsis = Uninstaller::Nsis(folder.join("uninst.exe"));
        assert_eq!(nsis.command(folder).1, r"/S _?=D:\Games\My Game");
        let msi = Uninstaller::Msi("{12345678-90AB-CDEF-1234-567890ABCDEF}".to_owned());
        assert_eq!(
            msi.command(folder),
            (
                PathBuf::from("msiexec.exe"),
                "/x {12345678-90AB-CDEF-1234-567890ABCDEF} /qn /norestart".to_owned()
            )
        );
        assert_eq!(msi.kind(), InstallerKind::Msi);
    }

    #[test]
    fn folders_are_removed_without_following_links() {
        let root = temp_dir("remove");
        let game = root.join("Game");
        fs::create_dir_all(game.join("data").join("maps")).unwrap();
        fs::write(game.join("Game.exe"), vec![0u8; 100]).unwrap();
        fs::write(game.join("data").join("maps").join("a.map"), vec![0u8; 50]).unwrap();
        let mut permissions = fs::metadata(game.join("Game.exe")).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(game.join("Game.exe"), permissions).unwrap();
        let outside = root.join("Saves");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("save.dat"), b"progress").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, game.join("saves")).unwrap();

        assert_eq!(size_of(&game), 150);
        assert_eq!(size_of(&game.join("Game.exe")), 100);
        assert!(remove_folder(&game, 3, Duration::ZERO).is_empty());
        assert!(!game.exists());
        assert!(outside.join("save.dat").exists());
        // A missing folder is already removed; a file is removed too.
        assert!(remove_folder(&game, 1, Duration::ZERO).is_empty());
        assert!(remove_folder(&outside.join("save.dat"), 1, Duration::ZERO).is_empty());
        assert!(!outside.join("save.dat").exists());
    }

    #[cfg(windows)]
    #[test]
    fn files_in_use_are_listed() {
        use std::os::windows::fs::OpenOptionsExt;

        let game = temp_dir("locked");
        fs::write(game.join("Game.exe"), b"MZ").unwrap();
        fs::write(game.join("other.dat"), b"data").unwrap();
        let open = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(game.join("Game.exe"))
            .unwrap();
        let left = remove_folder(&game, 2, Duration::from_millis(10));
        assert_eq!(left, vec![game.join("Game.exe")]);
        drop(open);
        assert!(remove_folder(&game, 1, Duration::ZERO).is_empty());
    }
}
