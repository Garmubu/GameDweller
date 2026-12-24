//! Installation of a release: detection, extraction, mounting, installer or copy, then
//! detection of the main executable.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::backup::Backup;
use crate::detect::{self, Detected, InstallerKind};
use crate::error::{InstallError, Result};
use crate::executables::{self, ExeSelection};
use crate::extract;
use crate::fsops;
use crate::installer::{self, InstallMode, InstallerOptions};
use crate::overlay::{self, Plan, Way};
use crate::platform;
use crate::progress::{ByteProgress, Observer, Phase, Progress};

/// Archives inside archives (or images) processed at most.
const MAX_DEPTH: usize = 3;

/// What the installation does to the target folder.
#[derive(Debug, Clone, Default)]
pub enum InstallScope {
    /// A game, in its own folder.
    #[default]
    Complete,
    /// A complete game that takes the place of the installed version.
    Replace(Replacement),
    /// An update or a DLC, over the installed game.
    Overlay(Overlay),
}

/// Replacement of an installed game by a complete one. The old version comes back when the
/// installation fails.
#[derive(Debug, Clone)]
pub struct Replacement {
    /// Folder of the backup, on the disk of the game.
    pub backup: PathBuf,
    /// Installation of the old version: the files changed later are saved games.
    pub installed_at: i64,
    /// Files added since by updates, with the time of each update: not saved games.
    pub written: Vec<(String, i64)>,
}

/// Application of an update or a DLC over an installed game. The game comes back as it was
/// when the installation fails.
#[derive(Debug, Clone, Default)]
pub struct Overlay {
    /// Folder of the game chosen by the user to receive the files; found otherwise.
    pub destination: Option<PathBuf>,
    /// Folder of the backup, on the disk of the game. None in the isolated test, which
    /// writes in the box.
    pub backup: Option<PathBuf>,
    /// The user refused the copy of the whole game made before an installer.
    pub without_copy: bool,
}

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
    /// Password of the protected archives of the release.
    pub password: Option<ArchivePassword>,
    pub scope: InstallScope,
}

/// Password of an archive: never printed (`Debug` shows `***`).
#[derive(Clone, PartialEq, Eq)]
pub struct ArchivePassword(String);

impl ArchivePassword {
    pub fn new(password: impl Into<String>) -> Self {
        Self(password.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ArchivePassword {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("***")
    }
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
    /// Archives that gave nothing to install (file names): the next way was tried.
    pub skipped: Vec<String>,
    /// Side files of the folders wrapping the game (links, notes), not copied.
    pub dropped: Vec<String>,
    /// Wrapping folders were found but the folder inside held no program: the whole
    /// download was installed.
    pub root_kept: bool,
    /// Files of the release that were not applied (`Crack/…` beside an installer): the user
    /// decides what to do with them.
    pub not_applied: Vec<String>,
    /// Saved games taken from the replaced version.
    pub carried_over: Vec<String>,
    /// The backup folder holds what is needed to go back.
    pub backed_up: bool,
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
    detect::detect(source, excluded).map(preview_of)
}

fn preview_of(detected: Detected) -> InstallPreview {
    let requires_administrator = match detected.kind {
        InstallerKind::InnoSetup | InstallerKind::Nsis | InstallerKind::OtherInstaller => {
            executables::requires_administrator(&detected.entry)
        }
        _ => None,
    };
    InstallPreview {
        silent: detected.kind != InstallerKind::OtherInstaller,
        kind: detected.kind,
        entry: detected.entry,
        requires_administrator,
    }
}

/// How a release would be applied over the installed game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayPreview {
    pub preview: InstallPreview,
    /// Files copied into the game, when the release holds them directly.
    pub files: Option<usize>,
    /// Those that replace a file of the game.
    pub replaced: usize,
}

/// Detects how an update or a DLC would be applied over the game installed in `game`.
/// `None`: nothing in the release matches the game.
pub fn preview_overlay(
    source: &Path,
    excluded: &[PathBuf],
    game: &Path,
    destination: Option<&Path>,
) -> Option<OverlayPreview> {
    match overlay::ways(source, excluded, game, destination)
        .into_iter()
        .next()?
    {
        Way::Files(plan) => Some(OverlayPreview {
            files: Some(plan.files.len()),
            replaced: plan.files.iter().filter(|file| file.replaces).count(),
            preview: InstallPreview {
                kind: InstallerKind::Portable,
                entry: plan.root,
                silent: true,
                requires_administrator: None,
            },
        }),
        Way::Entry(detected) => Some(OverlayPreview {
            preview: preview_of(detected),
            files: None,
            replaced: 0,
        }),
    }
}

#[derive(Default)]
struct State {
    kinds: Vec<InstallerKind>,
    interactive: bool,
    elevated: bool,
    skipped: Vec<String>,
    dropped: Vec<String>,
    root_kept: bool,
    not_applied: Vec<String>,
    backup: Option<Backup>,
}

/// Ways tried at most at one level when archives give nothing to install.
const MAX_ATTEMPTS: usize = 3;

/// Installs a release and ranks the executables of the result. An installed game that the
/// installation failed to change is put back as it was.
pub fn install(request: &InstallRequest, observer: &dyn Observer) -> Result<InstallOutcome> {
    observer.progress(Progress::new(Phase::Preparing));
    let mut state = State::default();
    let result = install_into(request, observer, &mut state);
    fsops::remove_dir(&request.work_dir);
    let carried_over = match result {
        Ok(carried_over) => carried_over,
        Err(error) => {
            if let Some(backup) = &state.backup {
                tracing::info!(target = %request.target.display(), "restoring the previous version");
                backup
                    .restore(&request.target, observer)
                    .map_err(|failure| {
                        tracing::error!(%error, %failure, "the previous version is not restored");
                        InstallError::RestoreFailed(failure.to_string())
                    })?;
                backup.delete();
            }
            return Err(error);
        }
    };
    observer.progress(Progress::new(Phase::Detecting));
    let executables = executables::find_executables(&request.target, &request.title);
    Ok(InstallOutcome {
        kinds: state.kinds,
        interactive: state.interactive,
        elevated: state.elevated,
        executables,
        skipped: state.skipped,
        dropped: state.dropped,
        root_kept: state.root_kept,
        not_applied: state.not_applied,
        carried_over,
        backed_up: state.backup.is_some(),
    })
}

/// Prepares the target folder, installs the release into it and returns the saved games
/// taken from the replaced version.
fn install_into(
    request: &InstallRequest,
    observer: &dyn Observer,
    state: &mut State,
) -> Result<Vec<String>> {
    if let InstallScope::Replace(replacement) = &request.scope
        && request.target.is_dir()
    {
        state.backup = Some(Backup::of_folder(&replacement.backup, &request.target)?);
    }
    fs::create_dir_all(&request.target)
        .map_err(|error| InstallError::io(&request.target, error))?;
    process(request, &request.source, false, 0, observer, state)?;
    match (&request.scope, &mut state.backup) {
        (InstallScope::Replace(replacement), Some(backup)) => backup.carry_over(
            &request.target,
            replacement.installed_at,
            &replacement.written,
        ),
        _ => Ok(Vec::new()),
    }
}

/// The ways to install a content, best first.
fn ways(request: &InstallRequest, source: &Path, excluded: &[PathBuf]) -> Vec<Way> {
    match &request.scope {
        InstallScope::Overlay(overlay) => overlay::ways(
            source,
            excluded,
            &request.target,
            overlay.destination.as_deref(),
        ),
        _ => detect::candidates(source, excluded)
            .into_iter()
            .map(Way::Entry)
            .collect(),
    }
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
    let nothing = |path: &Path| match request.scope {
        InstallScope::Overlay(_) => InstallError::NoMatch(path.to_path_buf()),
        _ => InstallError::NothingToInstall(path.to_path_buf()),
    };
    let mut last = nothing(source);
    for way in ways(request, source, excluded)
        .into_iter()
        .take(MAX_ATTEMPTS)
    {
        let detected = match way {
            Way::Files(plan) => return apply(request, &plan, owned, observer, state),
            Way::Entry(detected) => detected,
        };
        let steps = state.kinds.len();
        match step(request, source, &detected, owned, depth, observer, state) {
            // An archive of the game folder (cache, bonus…) taken for the release: the
            // next way is tried.
            Err(InstallError::NothingToInstall(path) | InstallError::NoMatch(path))
                if detected.kind.is_archive() =>
            {
                tracing::info!(entry = %detected.entry.display(), "archive without installable content, next candidate");
                state.kinds.truncate(steps);
                state.skipped.push(
                    detected
                        .entry
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                );
                last = nothing(&path);
            }
            result => return result,
        }
    }
    Err(last)
}

/// Copies the files of an update over the game, after setting aside those they replace.
fn apply(
    request: &InstallRequest,
    plan: &Plan,
    owned: bool,
    observer: &dyn Observer,
    state: &mut State,
) -> Result<()> {
    tracing::info!(root = %plan.root.display(), files = plan.files.len(), "files applied over the game");
    state.kinds.push(InstallerKind::Portable);
    state.not_applied.extend(plan.left_out.iter().cloned());
    let size: u64 = plan.files.iter().map(|file| file.size).sum();
    if !owned
        && let Some(available) = platform::free_space(&request.target)
        && available < size
    {
        return Err(InstallError::NotEnoughSpace {
            needed: size,
            available,
        });
    }
    if let InstallScope::Overlay(Overlay {
        backup: Some(folder),
        ..
    }) = &request.scope
    {
        state.backup = Some(Backup::of_files(folder, &request.target, &plan.files)?);
    }
    let mut progress = ByteProgress::new(observer, Phase::Copying, size);
    for file in &plan.files {
        if observer.cancelled() {
            return Err(InstallError::Cancelled);
        }
        progress.set_detail(file.relative.to_string_lossy());
        if let Some(backup) = &state.backup {
            backup.set_aside(&request.target, &file.relative)?;
        }
        let target = request.target.join(&file.relative);
        if owned {
            fsops::move_file(&file.source, &target, &mut progress)?;
        } else {
            fsops::copy_file(&file.source, &target, &mut progress)?;
        }
    }
    progress.finish();
    Ok(())
}

/// Installs one detected release: extracts an archive and continues with its content,
/// mounts a disc image, runs an installer or copies a portable game.
fn step(
    request: &InstallRequest,
    source: &Path,
    detected: &Detected,
    owned: bool,
    depth: usize,
    observer: &dyn Observer,
    state: &mut State,
) -> Result<()> {
    let excluded: &[PathBuf] = if depth == 0 { &request.excluded } else { &[] };
    tracing::info!(kind = detected.kind.as_str(), entry = %detected.entry.display(), "installation step");
    state.kinds.push(detected.kind);
    match detected.kind {
        InstallerKind::Zip | InstallerKind::SevenZip | InstallerKind::Rar => {
            let staging = request.work_dir.join(format!("extract-{depth}"));
            fsops::remove_dir(&staging);
            let password = request.password.as_ref().map(ArchivePassword::expose);
            let result =
                extract::extract(detected.kind, &detected.entry, &staging, observer, password)
                    .and_then(|()| process(request, &staging, true, depth + 1, observer, state));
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
            state
                .not_applied
                .extend(overlay::beside_installer(source, &detected.entry, excluded));
            if let InstallScope::Overlay(Overlay {
                backup: Some(folder),
                without_copy: false,
                ..
            }) = &request.scope
            {
                state.backup = Some(Backup::of_game(folder, &request.target, observer)?);
            }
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
            let root = fsops::effective_root(&detected.entry, excluded);
            state.root_kept |= root.kept;
            state.dropped.extend(root.dropped.iter().map(|path| {
                path.strip_prefix(&detected.entry)
                    .unwrap_or(path)
                    .display()
                    .to_string()
            }));
            if owned {
                let mut progress = ByteProgress::new(observer, Phase::Copying, 0);
                fsops::move_tree(&root.path, &request.target, &mut progress)
            } else {
                let files = fsops::list_tree(&root.path, excluded);
                let mut progress =
                    ByteProgress::new(observer, Phase::Copying, fsops::total_size(&files));
                fsops::copy_tree(&root.path, &request.target, excluded, &mut progress).map(|_| ())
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
            password: None,
            scope: InstallScope::Complete,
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

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, content) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap();
    }

    /// Files of a folder, with their content.
    fn files_of(root: &Path) -> Vec<(String, String)> {
        fsops::list_tree(root, &[])
            .into_iter()
            .map(|(path, _)| {
                let relative = path.strip_prefix(root).unwrap().to_string_lossy();
                let content = fs::read(&path).unwrap();
                (
                    relative.replace('\\', "/"),
                    String::from_utf8_lossy(&content).into_owned(),
                )
            })
            .collect()
    }

    /// An installed game and the request of an update of it.
    fn installed_game(name: &str, scope: fn(PathBuf) -> InstallScope) -> (PathBuf, InstallRequest) {
        let root = temp_dir(name);
        let mut request = request(&root, root.join("download"), vec![]);
        fs::create_dir_all(&request.source).unwrap();
        fs::create_dir_all(request.target.join("Hades_Data")).unwrap();
        fs::write(request.target.join("Hades.exe"), b"MZ 1").unwrap();
        fs::write(request.target.join("Hades_Data/level0"), b"level 1").unwrap();
        request.scope = scope(root.join("library/.gamedweller/backups/Hades/1"));
        (root, request)
    }

    fn overlay(backup: PathBuf) -> InstallScope {
        InstallScope::Overlay(Overlay {
            backup: Some(backup),
            ..Overlay::default()
        })
    }

    fn replacement(backup: PathBuf) -> InstallScope {
        InstallScope::Replace(Replacement {
            backup,
            installed_at: 0,
            written: vec![],
        })
    }

    #[test]
    fn an_update_without_program_is_applied_then_undone() {
        let (root, request) = installed_game("overlay", overlay);
        let before = files_of(&request.target);
        write_zip(
            &request.source.join("update.zip"),
            &[
                ("Update/Hades_Data/level0", b"level 2".as_slice()),
                ("Update/Hades_Data/level1", b"new"),
                ("Update/readme.txt", b"notes"),
            ],
        );
        let outcome = install(&request, &crate::progress::Silent).unwrap();
        assert_eq!(outcome.kinds_label(), "zip+portable");
        assert!(outcome.backed_up);
        assert_eq!(outcome.executables.best().unwrap().relative, "Hades.exe");
        let after = files_of(&request.target);
        assert_eq!(after.len(), 3);
        assert_eq!(after[1], ("Hades_Data/level0".into(), "level 2".into()));

        let mut backup = Backup::open(&root.join("library/.gamedweller/backups/Hades/1")).unwrap();
        backup.finish(&request.target).unwrap();
        backup
            .roll_back(&request.target, &crate::progress::Silent)
            .unwrap();
        assert_eq!(files_of(&request.target), before);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_update_of_another_game_changes_nothing() {
        let (root, request) = installed_game("overlay-other", overlay);
        let before = files_of(&request.target);
        fs::create_dir_all(request.source.join("Other")).unwrap();
        fs::write(request.source.join("Other/data.pak"), b"x").unwrap();
        let error = install(&request, &crate::progress::Silent).unwrap_err();
        assert_eq!(error.code(), "install_no_match");
        assert_eq!(files_of(&request.target), before);
        assert!(!root.join("library/.gamedweller").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    /// Cancels as soon as a phase begins.
    struct CancelAt(Phase, std::sync::atomic::AtomicBool);

    impl Observer for CancelAt {
        fn progress(&self, progress: Progress) {
            if progress.phase == self.0 {
                self.1.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }

        fn cancelled(&self) -> bool {
            self.1.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    #[test]
    fn a_cancelled_update_gives_the_game_back() {
        for scope in [overlay as fn(PathBuf) -> InstallScope, replacement] {
            let (root, request) = installed_game("cancelled", scope);
            let before = files_of(&request.target);
            fs::write(request.source.join("Hades.exe"), b"MZ 2").unwrap();
            let observer = CancelAt(Phase::Copying, false.into());
            let error = install(&request, &observer).unwrap_err();
            assert!(matches!(error, InstallError::Cancelled));
            assert_eq!(files_of(&request.target), before);
            assert!(fsops::list_tree(&root.join("library/.gamedweller"), &[]).is_empty());
            fs::remove_dir_all(&root).unwrap();
        }
    }

    #[test]
    fn a_complete_game_takes_the_place_of_the_old_one() {
        let (root, request) = installed_game("replace", replacement);
        fs::write(request.target.join("slot1.sav"), b"progress").unwrap();
        fs::write(request.target.join("old.dll"), b"MZ").unwrap();
        // Nothing to install: the old version comes back.
        let before = files_of(&request.target);
        fs::write(request.source.join("notes.txt"), b"x").unwrap();
        let error = install(&request, &crate::progress::Silent).unwrap_err();
        assert_eq!(error.code(), "install_nothing");
        assert_eq!(files_of(&request.target), before);

        fs::write(request.source.join("Hades.exe"), b"MZ 2").unwrap();
        let outcome = install(&request, &crate::progress::Silent).unwrap();
        // With no known installation date, every file but the programs is a saved game.
        assert_eq!(outcome.carried_over, ["Hades_Data/level0", "slot1.sav"]);
        let names: Vec<String> = files_of(&request.target).into_iter().map(|f| f.0).collect();
        assert_eq!(
            names,
            ["Hades.exe", "Hades_Data/level0", "notes.txt", "slot1.sav"]
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_update_is_previewed_before_anything_is_written() {
        let (root, request) = installed_game("overlay-preview", overlay);
        assert_eq!(
            preview_overlay(&request.source, &[], &request.target, None),
            None
        );
        fs::create_dir_all(request.source.join("Hades_Data")).unwrap();
        fs::write(request.source.join("Hades_Data/level0"), b"2").unwrap();
        fs::write(request.source.join("Hades_Data/level1"), b"2").unwrap();
        let found = preview_overlay(&request.source, &[], &request.target, None).unwrap();
        assert_eq!((found.files, found.replaced), (Some(2), 1));
        assert_eq!(found.preview.kind, InstallerKind::Portable);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn installs_the_game_beside_its_cache_archive() {
        // Hollow Knight v1.5.78 (GOG): two wrapping folders with links of the download
        // site, a Unity game with `webcache.zip`, redistributables and a bonus archive.
        let root = temp_dir("hollow");
        let download = root.join("download");
        let outer = download.join("Hollow.Knight.v1.5.78");
        let game = outer.join("Hollow.Knight.v1.5.78");
        fs::create_dir_all(game.join("Hollow Knight_Data")).unwrap();
        fs::create_dir_all(game.join("_Redist")).unwrap();
        fs::create_dir_all(game.join("Bonus")).unwrap();
        fs::write(download.join("Visit us.url"), b"[InternetShortcut]").unwrap();
        fs::write(outer.join("README.txt"), b"downloaded from").unwrap();
        fs::write(game.join("Hollow Knight.exe"), b"MZ game").unwrap();
        fs::write(game.join("UnityPlayer.dll"), b"MZ").unwrap();
        fs::write(game.join("UnityCrashHandler64.exe"), b"MZ").unwrap();
        fs::write(game.join("Hollow Knight_Data").join("level0"), b"data").unwrap();
        fs::write(
            game.join("_Redist").join("vcredist_x64.exe"),
            b"MZ Inno Setup",
        )
        .unwrap();
        write_zip(&game.join("webcache.zip"), &[("index.html", b"<html>")]);
        write_zip(
            &game.join("Bonus").join("artbook.zip"),
            &[("art.pdf", b"pdf")],
        );

        let request = request(&root, download, Vec::new());
        let outcome = install(&request, &crate::progress::Silent).unwrap();
        assert_eq!(outcome.kinds, vec![InstallerKind::Portable]);
        assert!(request.target.join("Hollow Knight.exe").is_file());
        assert!(request.target.join("webcache.zip").is_file());
        assert!(!request.target.join("Visit us.url").exists());
        assert!(!request.target.join("README.txt").exists());
        assert!(!request.target.join("Hollow.Knight.v1.5.78").exists());
        assert_eq!(
            outcome.executables.best().unwrap().relative,
            "Hollow Knight.exe"
        );
        let mut dropped = outcome.dropped.clone();
        dropped.sort();
        assert_eq!(dropped.len(), 2, "{dropped:?}");
        assert!(dropped.iter().any(|path| path.ends_with("Visit us.url")));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn tries_the_next_way_when_an_archive_gives_nothing() {
        let root = temp_dir("backtrack");
        let download = root.join("download");
        fs::create_dir_all(download.join("Game")).unwrap();
        write_zip(&download.join("extras.zip"), &[("readme.txt", b"hello")]);
        fs::write(download.join("Game").join("Game.exe"), b"MZ game").unwrap();

        let request = request(&root, download, Vec::new());
        let outcome = install(&request, &crate::progress::Silent).unwrap();
        assert_eq!(outcome.kinds, vec![InstallerKind::Portable]);
        assert_eq!(outcome.skipped, vec!["extras.zip"]);
        assert!(request.target.join("Game").join("Game.exe").is_file());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn extracts_an_archive_beside_a_link() {
        let root = temp_dir("beside-link");
        let download = root.join("download");
        fs::create_dir_all(&download).unwrap();
        write_zip(&download.join("game.zip"), &[("Game/Game.exe", b"MZ game")]);
        fs::write(download.join("Download faster.url"), b"[InternetShortcut]").unwrap();
        let request = request(&root, download, Vec::new());
        let outcome = install(&request, &crate::progress::Silent).unwrap();
        assert_eq!(
            outcome.kinds,
            vec![InstallerKind::Zip, InstallerKind::Portable]
        );
        assert!(request.target.join("Game.exe").is_file());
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
    fn extracts_protected_zip_with_its_password() {
        let root = temp_dir("unlocked");
        let download = root.join("download");
        fs::create_dir_all(&download).unwrap();
        let file = fs::File::create(download.join("locked.zip")).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let aes = || {
            zip::write::SimpleFileOptions::default()
                .with_aes_encryption(zip::AesMode::Aes256, "secret")
        };
        writer.start_file("Game/Game.exe", aes()).unwrap();
        writer.write_all(b"MZ game").unwrap();
        writer.start_file("Game/data.pak", aes()).unwrap();
        writer.write_all(&[7u8; 4096]).unwrap();
        writer.finish().unwrap();

        let mut request = request(&root, download, Vec::new());
        request.password = Some(ArchivePassword::new("wrong"));
        let error = install(&request, &crate::progress::Silent).unwrap_err();
        assert_eq!(error.code(), "install_wrong_password");

        fsops::remove_dir(&request.target);
        request.password = Some(ArchivePassword::new("secret"));
        install(&request, &crate::progress::Silent).unwrap();
        assert_eq!(
            fs::read(request.target.join("Game.exe")).unwrap(),
            b"MZ game"
        );
        assert_eq!(
            fs::read(request.target.join("data.pak")).unwrap().len(),
            4096
        );
        // The password is never printed.
        assert!(!format!("{request:?}").contains("secret"));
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
