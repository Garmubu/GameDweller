//! Installation of a release: detection, extraction, mounting, installer or copy, then
//! detection of the main executable.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::detect::{self, InstallerKind};
use crate::error::{InstallError, Result};
use crate::executables::{self, ExeSelection};
use crate::extract;
use crate::fsops;
use crate::installer::{self, InstallMode, InstallerOptions};
use crate::platform;
use crate::progress::{ByteProgress, Observer, Phase, Progress};

/// Archives inside archives (or images) processed at most.
const MAX_DEPTH: usize = 3;

/// What to install and how.
#[derive(Debug, Clone)]
pub struct InstallRequest {
    /// Downloaded content: a file or a folder.
    pub source: PathBuf,
    /// Installation folder (`<library>\<title>`).
    pub target: PathBuf,
    /// Temporary folder for extracted archives, on the same drive as the target.
    pub work_dir: PathBuf,
    /// Game title, used to find the main executable.
    pub title: String,
    pub mode: InstallMode,
    pub interactive_fallback: bool,
    pub allow_elevation: bool,
    pub run_as_invoker: bool,
    /// Maximum duration of a silent installer.
    pub installer_timeout: Option<Duration>,
    /// Downloaded files that must be ignored (excluded dangerous files).
    pub excluded: Vec<PathBuf>,
    /// Disc images are mounted. Not in the isolated test: a box cannot mount an image.
    pub mount_images: bool,
}

/// Result of an installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallOutcome {
    /// Steps of the installation, outermost first (`[Zip, InnoSetup]`).
    pub kinds: Vec<InstallerKind>,
    pub interactive: bool,
    pub elevated: bool,
    pub executables: ExeSelection,
}

impl InstallOutcome {
    /// Steps as stored in the database (`zip+inno_setup`).
    pub fn kinds_label(&self) -> String {
        self.kinds
            .iter()
            .map(|kind| kind.as_str())
            .collect::<Vec<_>>()
            .join("+")
    }

    /// A setup program ran during the installation.
    pub fn ran_installer(&self) -> bool {
        self.kinds.iter().any(|kind| kind.is_installer())
    }
}

/// What would be done, without doing it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPreview {
    pub kind: InstallerKind,
    pub entry: PathBuf,
    /// A silent installation can be attempted (unknown installers are always run
    /// with their window).
    pub silent: bool,
    /// The installer asks for administrator rights in its manifest (when known).
    pub requires_administrator: Option<bool>,
}

/// Detects how a download would be installed.
pub fn preview(source: &Path, excluded: &[PathBuf]) -> Option<InstallPreview> {
    let detected = detect::detect(source, excluded)?;
    let requires_administrator = match detected.kind {
        InstallerKind::InnoSetup | InstallerKind::Nsis | InstallerKind::OtherInstaller => {
            executables::requires_administrator(&detected.entry)
        }
        _ => None,
    };
    Some(InstallPreview {
        silent: detected.kind != InstallerKind::OtherInstaller,
        kind: detected.kind,
        entry: detected.entry,
        requires_administrator,
    })
}

#[derive(Default)]
struct State {
    kinds: Vec<InstallerKind>,
    interactive: bool,
    elevated: bool,
}

/// Installs a release and ranks the executables of the result.
pub fn install(request: &InstallRequest, observer: &dyn Observer) -> Result<InstallOutcome> {
    observer.progress(Progress::new(Phase::Preparing));
    fs::create_dir_all(&request.target)
        .map_err(|error| InstallError::io(&request.target, error))?;
    let mut state = State::default();
    let result = process(request, &request.source, false, 0, observer, &mut state);
    fsops::remove_dir(&request.work_dir);
    result?;
    observer.progress(Progress::new(Phase::Detecting));
    let executables = executables::find_executables(&request.target, &request.title);
    Ok(InstallOutcome {
        kinds: state.kinds,
        interactive: state.interactive,
        elevated: state.elevated,
        executables,
    })
}

fn process(
    request: &InstallRequest,
    source: &Path,
    owned: bool,
    depth: usize,
    observer: &dyn Observer,
    state: &mut State,
) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(InstallError::TooDeep);
    }
    if observer.cancelled() {
        return Err(InstallError::Cancelled);
    }
    let excluded: &[PathBuf] = if depth == 0 { &request.excluded } else { &[] };
    let detected = detect::detect(source, excluded)
        .ok_or_else(|| InstallError::NothingToInstall(source.to_path_buf()))?;
    tracing::info!(kind = detected.kind.as_str(), entry = %detected.entry.display(), "installation step");
    state.kinds.push(detected.kind);
    match detected.kind {
        InstallerKind::Zip | InstallerKind::SevenZip | InstallerKind::Rar => {
            let staging = request.work_dir.join(format!("extract-{depth}"));
            fsops::remove_dir(&staging);
            extract::extract(detected.kind, &detected.entry, &staging, observer)?;
            let result = process(request, &staging, true, depth + 1, observer, state);
            fsops::remove_dir(&staging);
            result
        }
        InstallerKind::Iso => {
            if !request.mount_images {
                return Err(InstallError::DiscImageInSandbox);
            }
            observer.progress(Progress::new(Phase::Mounting));
            let image = platform::mount_iso(&detected.entry)?;
            process(request, image.root(), false, depth + 1, observer, state)
        }
        InstallerKind::InnoSetup
        | InstallerKind::Nsis
        | InstallerKind::Msi
        | InstallerKind::OtherInstaller => {
            let options = InstallerOptions {
                mode: request.mode,
                interactive_fallback: request.interactive_fallback,
                allow_elevation: request.allow_elevation,
                run_as_invoker: request.run_as_invoker,
                timeout: request.installer_timeout,
            };
            let run = installer::run_installer(
                detected.kind,
                &detected.entry,
                &request.target,
                &options,
                observer,
            )?;
            state.interactive |= run.interactive;
            state.elevated |= run.elevated;
            Ok(())
        }
        InstallerKind::Portable => {
            let root = fsops::effective_root(&detected.entry);
            if owned {
                let mut progress = ByteProgress::new(observer, Phase::Copying, 0);
                fsops::move_tree(&root, &request.target, &mut progress)
            } else {
                let files = fsops::list_tree(&root, excluded);
                let mut progress =
                    ByteProgress::new(observer, Phase::Copying, fsops::total_size(&files));
                fsops::copy_tree(&root, &request.target, excluded, &mut progress).map(|_| ())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::Mutex;

    use super::*;

    struct Recorder(Mutex<Vec<Phase>>);

    impl Observer for Recorder {
        fn progress(&self, progress: Progress) {
            if let Ok(mut phases) = self.0.lock()
                && phases.last() != Some(&progress.phase)
            {
                phases.push(progress.phase);
            }
        }

        fn cancelled(&self) -> bool {
            false
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gd-install-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn request(root: &Path, source: PathBuf, excluded: Vec<PathBuf>) -> InstallRequest {
        InstallRequest {
            source,
            target: root.join("library").join("Hades"),
            work_dir: root.join("library").join(".work"),
            title: "Hades".to_owned(),
            mode: InstallMode::Silent,
            interactive_fallback: false,
            allow_elevation: false,
            run_as_invoker: false,
            installer_timeout: None,
            excluded,
            mount_images: true,
        }
    }

    #[test]
    fn copies_portable_games_without_excluded_files() {
        let root = temp_dir("portable");
        let download = root.join("download").join("Hades-GROUP").join("Hades");
        fs::create_dir_all(download.join("x64")).unwrap();
        fs::write(download.join("x64").join("Hades.exe"), b"MZ").unwrap();
        fs::write(download.join("Content.pak"), b"data").unwrap();
        let bait = download.join("readme.lnk");
        fs::write(&bait, b"link").unwrap();
        let request = request(&root, root.join("download"), vec![bait]);
        let recorder = Recorder(Mutex::new(Vec::new()));
        let outcome = install(&request, &recorder).unwrap();
        assert_eq!(outcome.kinds, vec![InstallerKind::Portable]);
        assert!(request.target.join("x64").join("Hades.exe").is_file());
        assert!(request.target.join("Content.pak").is_file());
        assert!(!request.target.join("readme.lnk").exists());
        assert_eq!(
            outcome.executables.best().unwrap().relative,
            "x64/Hades.exe"
        );
        let phases = recorder.0.lock().unwrap().clone();
        assert_eq!(
            phases,
            vec![Phase::Preparing, Phase::Copying, Phase::Detecting]
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn extracts_zip_archives() {
        let root = temp_dir("zip");
        let download = root.join("download");
        fs::create_dir_all(&download).unwrap();
        let file = fs::File::create(download.join("hades.zip")).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.add_directory("Hades/", options).unwrap();
        writer.start_file("Hades/Hades.exe", options).unwrap();
        writer.write_all(b"MZ game").unwrap();
        writer.start_file("Hades/data/level.bin", options).unwrap();
        writer.write_all(&[7u8; 4096]).unwrap();
        writer.finish().unwrap();

        let request = request(&root, download, Vec::new());
        let outcome = install(&request, &crate::progress::Silent).unwrap();
        assert_eq!(
            outcome.kinds,
            vec![InstallerKind::Zip, InstallerKind::Portable]
        );
        assert!(request.target.join("Hades.exe").is_file());
        assert_eq!(
            fs::read(request.target.join("data").join("level.bin"))
                .unwrap()
                .len(),
            4096
        );
        assert!(!request.work_dir.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn refuses_zip_slip() {
        let root = temp_dir("slip");
        let download = root.join("download");
        fs::create_dir_all(&download).unwrap();
        let file = fs::File::create(download.join("evil.zip")).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("../../evil.exe", options).unwrap();
        writer.write_all(b"MZ").unwrap();
        writer.finish().unwrap();

        let request = request(&root, download, Vec::new());
        let error = install(&request, &crate::progress::Silent).unwrap_err();
        assert!(matches!(error, InstallError::UnsafePath(_)), "{error:?}");
        assert!(!root.join("evil.exe").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn reports_password_protected_zip() {
        let root = temp_dir("password");
        let download = root.join("download");
        fs::create_dir_all(&download).unwrap();
        let file = fs::File::create(download.join("locked.zip")).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .with_aes_encryption(zip::AesMode::Aes256, "secret");
        writer.start_file("game.exe", options).unwrap();
        writer.write_all(b"MZ").unwrap();
        writer.finish().unwrap();

        let request = request(&root, download, Vec::new());
        let error = install(&request, &crate::progress::Silent).unwrap_err();
        assert!(
            matches!(error, InstallError::PasswordProtected(_)),
            "{error:?}"
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn nothing_to_install() {
        let root = temp_dir("nothing");
        let download = root.join("download");
        fs::create_dir_all(&download).unwrap();
        fs::write(download.join("readme.txt"), b"hello").unwrap();
        let request = request(&root, download, Vec::new());
        let error = install(&request, &crate::progress::Silent).unwrap_err();
        assert_eq!(error.code(), "install_nothing");
        assert!(error.path().is_some());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn disc_images_are_not_mounted_in_the_sandbox() {
        let root = temp_dir("iso");
        let download = root.join("download");
        fs::create_dir_all(&download).unwrap();
        fs::write(download.join("game.iso"), vec![0u8; 4096]).unwrap();
        let mut request = request(&root, download, Vec::new());
        request.mount_images = false;
        let error = install(&request, &crate::progress::Silent).unwrap_err();
        assert_eq!(error.code(), "install_iso_sandbox");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn errors_give_their_file_and_detail() {
        let error = InstallError::Archive {
            path: PathBuf::from("Game.rar"),
            message: "bad header".to_owned(),
        };
        assert_eq!(error.path(), Some(Path::new("Game.rar")));
        assert_eq!(error.detail().as_deref(), Some("bad header"));
        assert_eq!(InstallError::TooDeep.detail(), None);
    }
}
