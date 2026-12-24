//! Backup of an installed game, made before an update changes it.
//!
//! A backup is a folder on the disk of the game: a state file, which says what to undo, and
//! the files needed to do it. The state is written before the game is touched, so that an
//! operation interrupted by a crash is undone at the next start.
//!
//! Three ways, by what changes the game:
//! - files copied over the game: only the replaced files are moved to the backup, and the
//!   added ones are listed;
//! - an installer, which may change anything: the whole game is copied first. Once it
//!   succeeded, only the files it changed are kept ([`Backup::finish`]);
//! - a complete game: the old folder is set aside, whole.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use gd_common::files::is_program_file;
use gd_common::time::now_ms;
use serde::{Deserialize, Serialize};

use crate::error::{InstallError, Result};
use crate::fsops::{self, copy_file, safe_join};
use crate::overlay::PlannedFile;
use crate::platform;
use crate::progress::{ByteProgress, Observer, Phase, Progress};
use crate::uninstall::{remove_file, remove_folder};

const STATE_FILE: &str = "backup.json";
/// Files of the game kept in the backup.
const FILES: &str = "files";
/// The newer game, while the older one takes its place back.
const SET_ASIDE: &str = "newer";
/// A file bigger than this is game data, not a saved game.
const MAX_SAVED_GAME: u64 = 100 * 1024 * 1024;

const REMOVE_ATTEMPTS: u32 = 3;
const REMOVE_PAUSE: Duration = Duration::from_millis(500);

/// What a backup holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupKind {
    /// The replaced files, and the list of the added ones.
    Files,
    /// A copy of the whole game.
    Copy,
    /// The old folder of the game.
    Folder,
}

/// Progress of the operation the backup protects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupStatus {
    /// The game is being changed.
    Running,
    /// The game was changed: the user may go back.
    Done,
    /// The user asked for the previous version, which is being put back.
    Restoring,
}

/// A file of the game before an installer changes it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct FileStamp {
    path: String,
    size: u64,
    modified: i64,
    /// Last change of the file itself, which a program cannot set back.
    changed: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    kind: BackupKind,
    status: BackupStatus,
    created_at: i64,
    /// End of the operation: what changed later comes from the game.
    finished_at: Option<i64>,
    /// Files and folders that were not there, `/` separated.
    added: Vec<String>,
    added_folders: Vec<String>,
    /// Saved games taken from the old folder.
    carried: Vec<String>,
    /// Files and folders of the game before the installer.
    before: Vec<FileStamp>,
    before_folders: Vec<String>,
}

/// A backup folder.
#[derive(Debug)]
pub struct Backup {
    folder: PathBuf,
    state: State,
}

fn milliseconds(time: std::io::Result<std::time::SystemTime>) -> i64 {
    time.ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

/// Relative path as it is written in the state.
fn relative_text(path: &Path, root: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    Some(relative.to_string_lossy().replace('\\', "/"))
}

fn stamp(root: &Path, path: &Path) -> Option<FileStamp> {
    let metadata = fs::symlink_metadata(path).ok()?;
    Some(FileStamp {
        path: relative_text(path, root)?,
        size: metadata.len(),
        modified: milliseconds(metadata.modified()),
        changed: platform::change_time(path),
    })
}

/// Path compared with others: Windows does not tell the upper case letters apart.
fn key(text: &str) -> String {
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.to_owned()
    }
}

/// Folders of a tree (not the root itself), parents first. Links are not followed.
fn list_folders(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                stack.push(entry.path());
                found.push(entry.path());
            }
        }
    }
    found.sort();
    found
}

/// Folder of a file that is going to be renamed to `path`.
fn create_parent(path: &Path) -> Result<()> {
    match path.parent() {
        Some(parent) => fs::create_dir_all(parent).map_err(|error| InstallError::io(parent, error)),
        None => Ok(()),
    }
}

fn move_file(from: &Path, to: &Path) -> Result<()> {
    create_parent(to)?;
    fs::rename(from, to).map_err(|error| InstallError::io(from, error))
}

/// Renames the folder of a game. A program holding one of its files makes Windows refuse.
fn move_folder(from: &Path, to: &Path) -> Result<()> {
    create_parent(to)?;
    fs::rename(from, to).map_err(|error| match error.kind() {
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ResourceBusy => {
            InstallError::InUse(from.to_path_buf())
        }
        _ => InstallError::io(from, error),
    })
}

impl Backup {
    fn create(folder: &Path, state: State) -> Result<Self> {
        fs::create_dir_all(folder).map_err(|error| InstallError::io(folder, error))?;
        let backup = Self {
            folder: folder.to_path_buf(),
            state,
        };
        backup.save()?;
        Ok(backup)
    }

    fn new_state(kind: BackupKind) -> State {
        State {
            kind,
            status: BackupStatus::Running,
            created_at: now_ms(),
            finished_at: None,
            added: Vec::new(),
            added_folders: Vec::new(),
            carried: Vec::new(),
            before: Vec::new(),
            before_folders: Vec::new(),
        }
    }

    /// Reads a backup left on the disk.
    pub fn open(folder: &Path) -> Result<Self> {
        let path = folder.join(STATE_FILE);
        let bytes = fs::read(&path).map_err(|error| InstallError::io(&path, error))?;
        let state = serde_json::from_slice(&bytes)
            .map_err(|error| InstallError::io(&path, std::io::Error::other(error)))?;
        Ok(Self {
            folder: folder.to_path_buf(),
            state,
        })
    }

    /// Writes the state through a temporary file: it is never seen half written.
    fn save(&self) -> Result<()> {
        let path = self.folder.join(STATE_FILE);
        let temporary = path.with_extension("tmp");
        let write = || -> std::io::Result<()> {
            let file = fs::File::create(&temporary)?;
            let mut writer = std::io::BufWriter::new(file);
            serde_json::to_writer(&mut writer, &self.state)?;
            let file = writer.into_inner().map_err(|error| error.into_error())?;
            file.sync_all()?;
            fs::rename(&temporary, &path)
        };
        write().map_err(|error| InstallError::io(&path, error))
    }

    pub fn kind(&self) -> BackupKind {
        self.state.kind
    }

    pub fn status(&self) -> BackupStatus {
        self.state.status
    }

    pub fn created_at(&self) -> i64 {
        self.state.created_at
    }

    fn files(&self) -> PathBuf {
        self.folder.join(FILES)
    }

    /// Prepares the replacement of files of the game `target`: nothing is changed yet, each
    /// file is then given to [`Backup::set_aside`] before it is written.
    pub fn of_files(folder: &Path, target: &Path, plan: &[PlannedFile]) -> Result<Self> {
        let mut state = Self::new_state(BackupKind::Files);
        let mut folders = HashSet::new();
        for file in plan.iter().filter(|file| !file.replaces) {
            let path = target.join(&file.relative);
            state.added.extend(relative_text(&path, target));
            folders.extend(
                path.ancestors()
                    .skip(1)
                    .take_while(|parent| *parent != target && !parent.exists())
                    .filter_map(|parent| relative_text(parent, target)),
            );
        }
        state.added_folders = folders.into_iter().collect();
        state.added_folders.sort();
        Self::create(folder, state)
    }

    /// Moves the current version of a file to the backup, when there is one.
    pub fn set_aside(&self, target: &Path, relative: &Path) -> Result<()> {
        let current = target.join(relative);
        if fs::symlink_metadata(&current).is_err() {
            return Ok(());
        }
        move_file(&current, &self.files().join(relative))
    }

    /// Copies the whole game before an installer changes it. No hard links: a file changed
    /// in place would be changed in the backup too.
    pub fn of_game(folder: &Path, target: &Path, observer: &dyn Observer) -> Result<Self> {
        let copied = Self::copy_game(folder, target, observer);
        if copied.is_err() {
            delete_folder(folder);
        }
        copied
    }

    fn copy_game(folder: &Path, target: &Path, observer: &dyn Observer) -> Result<Self> {
        let files = fsops::list_tree(target, &[]);
        let size = fsops::total_size(&files);
        if let Some(available) = platform::free_space(folder)
            && available < size
        {
            return Err(InstallError::NotEnoughSpace {
                needed: size,
                available,
            });
        }
        let mut backup = Self::create(folder, Self::new_state(BackupKind::Copy))?;
        let mut progress = ByteProgress::new(observer, Phase::BackingUp, size);
        let copied = backup.files();
        for (path, _) in &files {
            let Ok(relative) = path.strip_prefix(target) else {
                continue;
            };
            progress.set_detail(relative.to_string_lossy());
            copy_file(path, &copied.join(relative), &mut progress)?;
            if let Ok(modified) = fs::symlink_metadata(path).and_then(|meta| meta.modified()) {
                set_modified(&copied.join(relative), modified);
            }
        }
        progress.finish();
        backup.state.before = files
            .iter()
            .filter_map(|(path, _)| stamp(target, path))
            .collect();
        backup.state.before_folders = list_folders(target)
            .iter()
            .filter_map(|path| relative_text(path, target))
            .collect();
        backup.save()?;
        Ok(backup)
    }

    /// Sets the whole folder of the game aside, for a complete new version.
    pub fn of_folder(folder: &Path, target: &Path) -> Result<Self> {
        let backup = Self::create(folder, Self::new_state(BackupKind::Folder))?;
        if let Err(error) = move_folder(target, &backup.files()) {
            backup.delete();
            return Err(error);
        }
        Ok(backup)
    }

    /// Whether a file of the game is not the one of the backup any more.
    fn is_changed(&self, target: &Path, before: &FileStamp) -> bool {
        let path = target.join(&before.path);
        let Some(now) = stamp(target, &path) else {
            return true;
        };
        if now.size != before.size || now.modified != before.modified {
            return true;
        }
        match (now.changed, before.changed) {
            (Some(now), Some(before)) => now != before,
            // a disk that does not tell the last change: the contents decide
            _ => !same_content(&path, &self.files().join(&before.path)),
        }
    }

    /// Files and folders of the game that were not there before the installer.
    fn added_since(&self, target: &Path) -> (Vec<String>, Vec<String>) {
        let state = &self.state;
        let files: HashSet<String> = state.before.iter().map(|file| key(&file.path)).collect();
        let folders: HashSet<String> = state.before_folders.iter().map(|path| key(path)).collect();
        let new = |path: &Path, known: &HashSet<String>| {
            relative_text(path, target).filter(|text| !known.contains(&key(text)))
        };
        (
            fsops::list_tree(target, &[])
                .iter()
                .filter_map(|(path, _)| new(path, &files))
                .collect(),
            list_folders(target)
                .iter()
                .filter_map(|path| new(path, &folders))
                .collect(),
        )
    }

    /// After a success: the user can now go back. The copy of the whole game keeps only the
    /// files that changed. Returns the files added by the update.
    pub fn finish(&mut self, target: &Path) -> Result<Vec<String>> {
        if self.state.kind == BackupKind::Copy {
            let (added, added_folders) = self.added_since(target);
            for file in &self.state.before {
                if !self.is_changed(target, file)
                    && let Ok(copy) = safe_join(&self.files(), &file.path)
                {
                    remove_file(&copy).map_err(|error| InstallError::io(copy, error))?;
                }
            }
            remove_empty_folders(&self.files());
            self.state.added = added;
            self.state.added_folders = added_folders;
            self.state.before.clear();
            self.state.before_folders.clear();
            self.state.kind = BackupKind::Files;
        }
        self.state.status = BackupStatus::Done;
        self.state.finished_at = Some(now_ms());
        self.save()?;
        Ok(self.state.added.clone())
    }

    /// Takes the saved games of the old folder that the new version does not have: the files
    /// changed after the installation (`installed_at`), never a program. `written` lists the
    /// files that updates added since, with the time of each: they are not saved games.
    pub fn carry_over(
        &mut self,
        target: &Path,
        installed_at: i64,
        written: &[(String, i64)],
    ) -> Result<Vec<String>> {
        let old = self.files();
        let taken = saved_games(&old, target, |path, modified| {
            let since = written
                .iter()
                .filter(|(file, _)| file.eq_ignore_ascii_case(path))
                .map(|(_, at)| *at)
                .max()
                .unwrap_or(installed_at);
            modified > since
        })?;
        self.state.carried = taken.clone();
        self.save()?;
        Ok(taken)
    }

    /// Puts the previous version back after a failure or an interruption. Can be started
    /// again when it was itself interrupted.
    pub fn restore(&self, target: &Path, observer: &dyn Observer) -> Result<()> {
        observer.progress(Progress::new(Phase::Restoring));
        match self.state.kind {
            BackupKind::Files => self.restore_files(target),
            // Interrupted while the game was being copied: nothing was changed.
            BackupKind::Copy if self.state.before.is_empty() => Ok(()),
            BackupKind::Copy => self.restore_copy(target),
            BackupKind::Folder => self.restore_folder(target).map(|_| ()),
        }
    }

    /// The user goes back to the previous version: the saved games stay as they are now.
    /// Returns the files kept from the newer version.
    pub fn roll_back(&mut self, target: &Path, observer: &dyn Observer) -> Result<Vec<String>> {
        if self.state.kind == BackupKind::Copy {
            self.finish(target)?;
        }
        observer.progress(Progress::new(Phase::Restoring));
        self.state.status = BackupStatus::Restoring;
        self.save()?;
        if self.state.kind != BackupKind::Folder {
            self.restore_files(target)?;
            return Ok(Vec::new());
        }
        let Some(newer) = self.restore_folder(target)? else {
            return Ok(Vec::new());
        };
        let finished_at = self.state.finished_at.unwrap_or(self.state.created_at);
        let mut kept = saved_games(&newer, target, |_, modified| modified > finished_at)?;
        // The games that were taken from this folder may have gone on since.
        for relative in &self.state.carried {
            let (from, to) = (safe_join(&newer, relative)?, safe_join(target, relative)?);
            let modified = fs::symlink_metadata(&from).map(|meta| milliseconds(meta.modified()));
            if modified.is_ok_and(|modified| modified > finished_at) {
                copy_saved_game(&from, &to)?;
                kept.push(relative.clone());
            }
        }
        Ok(kept)
    }

    fn restore_files(&self, target: &Path) -> Result<()> {
        let files = self.files();
        for (path, _) in fsops::list_tree(&files, &[]) {
            let Ok(relative) = path.strip_prefix(&files) else {
                continue;
            };
            let current = target.join(relative);
            remove_file(&current).map_err(|error| InstallError::io(&current, error))?;
            move_file(&path, &current)?;
        }
        remove_added(target, &self.state.added, &self.state.added_folders)
    }

    fn restore_copy(&self, target: &Path) -> Result<()> {
        let files = self.files();
        for before in &self.state.before {
            let copy = safe_join(&files, &before.path)?;
            // A file already put back is not in the copy any more.
            if copy.is_file() && self.is_changed(target, before) {
                let current = target.join(&before.path);
                remove_file(&current).map_err(|error| InstallError::io(&current, error))?;
                move_file(&copy, &current)?;
            }
        }
        let (added, folders) = self.added_since(target);
        remove_added(target, &added, &folders)
    }

    /// Exchanges the two versions. Returns the folder holding the newer one, if any.
    fn restore_folder(&self, target: &Path) -> Result<Option<PathBuf>> {
        let (old, newer) = (self.files(), self.folder.join(SET_ASIDE));
        if old.is_dir() {
            if target.exists() {
                let free = if newer.exists() {
                    // something wrote there after a first attempt that was interrupted
                    self.folder.join(format!("{SET_ASIDE}-{}", now_ms()))
                } else {
                    newer.clone()
                };
                move_folder(target, &free)?;
            }
            move_folder(&old, target)?;
        }
        Ok(newer.is_dir().then_some(newer))
    }

    /// Deletes the backup. Returns whether nothing is left of it.
    pub fn delete(&self) -> bool {
        delete_folder(&self.folder)
    }
}

/// Deletes the files added by an update, then its folders left empty, the deepest first.
fn remove_added(target: &Path, files: &[String], folders: &[String]) -> Result<()> {
    for relative in files {
        let path = safe_join(target, relative)?;
        remove_file(&path).map_err(|error| InstallError::io(path, error))?;
    }
    for relative in folders.iter().rev() {
        let _ = fs::remove_dir(safe_join(target, relative)?);
    }
    Ok(())
}

/// Deletes a backup folder, even without a readable state.
pub fn delete_folder(folder: &Path) -> bool {
    remove_folder(folder, REMOVE_ATTEMPTS, REMOVE_PAUSE).is_empty()
}

/// Copies the files of `from` that `to` does not have, changed by the game according to
/// `is_recent` (relative path, time of the last change). Programs are never taken.
fn saved_games(
    from: &Path,
    to: &Path,
    is_recent: impl Fn(&str, i64) -> bool,
) -> Result<Vec<String>> {
    let mut taken = Vec::new();
    for (path, size) in fsops::list_tree(from, &[]) {
        let Some(relative) = relative_text(&path, from) else {
            continue;
        };
        let modified = fs::symlink_metadata(&path).map(|meta| milliseconds(meta.modified()));
        let destination = safe_join(to, &relative)?;
        if size > MAX_SAVED_GAME
            || is_program_file(&relative)
            || destination.exists()
            || !modified.is_ok_and(|modified| is_recent(&relative, modified))
        {
            continue;
        }
        copy_saved_game(&path, &destination)?;
        taken.push(relative);
    }
    Ok(taken)
}

fn copy_saved_game(from: &Path, to: &Path) -> Result<()> {
    create_parent(to)?;
    // written under another name first: an interrupted copy is not taken for the whole file
    let mut partial = to.as_os_str().to_owned();
    partial.push(".gdpart");
    let partial = PathBuf::from(partial);
    fs::copy(from, &partial).map_err(|error| InstallError::io(from, error))?;
    if let Ok(modified) = fs::symlink_metadata(from).and_then(|metadata| metadata.modified()) {
        set_modified(&partial, modified);
    }
    remove_file(to).map_err(|error| InstallError::io(to, error))?;
    fs::rename(&partial, to).map_err(|error| InstallError::io(to, error))
}

/// Best effort: some disks do not keep the time given.
fn set_modified(path: &Path, modified: std::time::SystemTime) {
    if let Ok(file) = fs::File::options().write(true).open(path) {
        let _ = file.set_modified(modified);
    }
}

fn same_content(a: &Path, b: &Path) -> bool {
    use std::io::Read;

    let (Ok(mut a), Ok(mut b)) = (fs::File::open(a), fs::File::open(b)) else {
        return false;
    };
    let (mut left, mut right) = (vec![0u8; 1024 * 1024], vec![0u8; 1024 * 1024]);
    loop {
        let Ok(read) = a.read(&mut left) else {
            return false;
        };
        if read == 0 {
            return matches!(b.read(&mut right), Ok(0));
        }
        if b.read_exact(&mut right[..read]).is_err() || left[..read] != right[..read] {
            return false;
        }
    }
}

fn remove_empty_folders(root: &Path) {
    for folder in list_folders(root).iter().rev() {
        let _ = fs::remove_dir(folder);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::SystemTime;

    use super::*;
    use crate::progress::Silent;

    type Tree = BTreeMap<String, Option<String>>;

    /// A content short enough to be read when a test fails.
    fn digest(content: &[u8]) -> Option<String> {
        use std::hash::{DefaultHasher, Hash, Hasher};

        let mut hasher = DefaultHasher::new();
        content.hash(&mut hasher);
        Some(format!("{} bytes {:x}", content.len(), hasher.finish()))
    }

    /// Content of a folder: its files, and its folders (`None`).
    fn tree(root: &Path) -> Tree {
        let mut found: Tree = list_folders(root)
            .iter()
            .map(|path| (relative_text(path, root).unwrap(), None))
            .collect();
        for (path, _) in fsops::list_tree(root, &[]) {
            found.insert(
                relative_text(&path, root).unwrap(),
                digest(&fs::read(&path).unwrap()),
            );
        }
        found
    }

    fn write(root: &Path, relative: &str, content: &[u8]) {
        let path = root.join(relative);
        create_parent(&path).unwrap();
        fs::write(path, content).unwrap();
    }

    fn date(path: &Path, offset_seconds: i64) {
        let now = SystemTime::now();
        let offset = Duration::from_secs(offset_seconds.unsigned_abs());
        set_modified(
            path,
            if offset_seconds < 0 {
                now - offset
            } else {
                now + offset
            },
        );
    }

    struct Fixture {
        root: PathBuf,
        game: PathBuf,
        backup: PathBuf,
        before: Tree,
    }

    /// An installed game with a saved game.
    fn fixture(name: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("gd-backup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let game = root.join("Hades");
        write(&game, "Hades.exe", b"MZ 1");
        write(&game, "data/level.pak", &[1u8; 5000]);
        write(&game, "data/same.pak", b"same");
        write(&game, "engine.dll", b"MZ old");
        fs::create_dir_all(game.join("empty")).unwrap();
        Fixture {
            backup: root.join(".gamedweller/backups/Hades/1"),
            before: tree(&game),
            root,
            game,
        }
    }

    /// Files of an update: two replaced, two added in new folders.
    fn plan(fixture: &Fixture) -> Vec<PlannedFile> {
        let update = fixture.root.join("update");
        [
            ("Hades.exe", b"MZ 2".as_slice(), true),
            ("data/level.pak", &[2u8; 3000], true),
            ("data/new/a/extra.pak", b"new", false),
            ("mods.pak", b"new", false),
        ]
        .into_iter()
        .map(|(relative, content, replaces)| {
            write(&update, relative, content);
            PlannedFile {
                source: update.join(relative),
                relative: PathBuf::from(relative),
                size: content.len() as u64,
                replaces,
            }
        })
        .collect()
    }

    fn apply(backup: &Backup, game: &Path, files: &[PlannedFile]) {
        for file in files {
            backup.set_aside(game, &file.relative).unwrap();
            write(
                game,
                &file.relative.to_string_lossy(),
                &fs::read(&file.source).unwrap(),
            );
        }
    }

    #[test]
    fn replaced_and_added_files_are_undone() {
        let f = fixture("files");
        let plan = plan(&f);
        let mut backup = Backup::of_files(&f.backup, &f.game, &plan).unwrap();
        apply(&backup, &f.game, &plan);
        assert_ne!(tree(&f.game), f.before);
        let added = backup.finish(&f.game).unwrap();
        assert_eq!(added, ["data/new/a/extra.pak", "mods.pak"]);
        assert_eq!(backup.status(), BackupStatus::Done);
        // Only the replaced files take place in the backup.
        assert_eq!(fsops::list_tree(&f.backup.join(FILES), &[]).len(), 2);

        // Played since: the saved game stays.
        write(&f.game, "saves/slot1.sav", b"progress");
        let mut again = Backup::open(&f.backup).unwrap();
        again.roll_back(&f.game, &Silent).unwrap();
        assert!(again.delete());
        let mut now = tree(&f.game);
        assert_eq!(now.remove("saves/slot1.sav"), Some(digest(b"progress")));
        now.remove("saves");
        assert_eq!(now, f.before);
        assert!(!f.backup.exists());
        fs::remove_dir_all(&f.root).unwrap();
    }

    #[test]
    fn an_interruption_at_any_step_is_undone() {
        // Files copied over the game, stopped after each of them, then between the moment a
        // file is set aside and the one its new version is written.
        for step in 0..=4 {
            for half in [false, true] {
                let f = fixture(&format!("cut-{step}-{half}"));
                let plan = plan(&f);
                let backup = Backup::of_files(&f.backup, &f.game, &plan).unwrap();
                apply(&backup, &f.game, &plan[..step]);
                if let Some(next) = plan.get(step).filter(|_| half) {
                    backup.set_aside(&f.game, &next.relative).unwrap();
                }
                drop(backup);
                let left = Backup::open(&f.backup).unwrap();
                assert_eq!(left.status(), BackupStatus::Running);
                left.restore(&f.game, &Silent).unwrap();
                // Interrupted again, then started again: the same result.
                left.restore(&f.game, &Silent).unwrap();
                assert_eq!(tree(&f.game), f.before, "after {step} files ({half})");
                fs::remove_dir_all(&f.root).unwrap();
            }
        }
    }

    #[test]
    fn an_installer_is_undone_whatever_it_changed() {
        let f = fixture("installer");
        let backup = Backup::of_game(&f.backup, &f.game, &Silent).unwrap();
        assert_eq!(backup.kind(), BackupKind::Copy);
        // Same size and same date: only the last change of the file tells it.
        let level = f.game.join("data/level.pak");
        let modified = fs::metadata(&level).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&level, [9u8; 5000]).unwrap();
        set_modified(&level, modified);
        fs::remove_file(f.game.join("engine.dll")).unwrap();
        fs::remove_dir(f.game.join("empty")).unwrap();
        write(&f.game, "unins000.exe", b"MZ");
        write(&f.game, "new/file.dat", b"x");

        Backup::open(&f.backup)
            .unwrap()
            .restore(&f.game, &Silent)
            .unwrap();
        let mut expected = f.before.clone();
        expected.remove("empty"); // an empty folder holds nothing to bring back
        assert_eq!(tree(&f.game), expected);
        Backup::open(&f.backup)
            .unwrap()
            .restore(&f.game, &Silent)
            .unwrap();
        assert_eq!(tree(&f.game), expected);
        fs::remove_dir_all(&f.root).unwrap();
    }

    #[test]
    fn a_copy_keeps_only_the_changed_files_after_a_success() {
        let f = fixture("reduced");
        let mut backup = Backup::of_game(&f.backup, &f.game, &Silent).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        write(&f.game, "Hades.exe", b"MZ 2");
        write(&f.game, "patch/extra.pak", b"x");
        assert_eq!(backup.finish(&f.game).unwrap(), ["patch/extra.pak"]);
        let kept = tree(&f.backup.join(FILES));
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["Hades.exe"]);

        write(&f.game, "saves/slot1.sav", b"progress");
        let mut again = Backup::open(&f.backup).unwrap();
        assert_eq!(again.kind(), BackupKind::Files);
        again.roll_back(&f.game, &Silent).unwrap();
        let mut now = tree(&f.game);
        assert!(now.remove("saves/slot1.sav").is_some());
        now.remove("saves");
        assert_eq!(now, f.before);
        fs::remove_dir_all(&f.root).unwrap();
    }

    #[test]
    fn an_interrupted_copy_of_the_game_changes_nothing() {
        let f = fixture("copying");
        // The copy stopped half way: the state does not list the game yet.
        let backup = Backup::create(&f.backup, Backup::new_state(BackupKind::Copy)).unwrap();
        write(&backup.files(), "Hades.exe", b"MZ 1");
        backup.restore(&f.game, &Silent).unwrap();
        assert_eq!(tree(&f.game), f.before);
        fs::remove_dir_all(&f.root).unwrap();
    }

    #[test]
    fn saved_games_follow_a_complete_replacement_both_ways() {
        let f = fixture("folder");
        let installed_at = now_ms();
        for (relative, content, offset) in [
            ("saves/slot1.sav", b"one".as_slice(), 60),
            ("saves/old.sav", b"shipped", -60),
            ("saves/cheat.dll", b"MZ", 60),
            ("data/update.pak", b"from an update", 60),
        ] {
            write(&f.game, relative, content);
            date(&f.game.join(relative), offset);
        }
        let before = tree(&f.game);

        let mut backup = Backup::of_folder(&f.backup, &f.game).unwrap();
        assert!(!f.game.exists());
        write(&f.game, "Hades.exe", b"MZ 2");
        write(&f.game, "data/level2.pak", b"new");
        let written = vec![("data/update.pak".to_owned(), installed_at + 120_000)];
        let taken = backup.carry_over(&f.game, installed_at, &written).unwrap();
        assert_eq!(taken, ["saves/slot1.sav"]);
        assert!(!f.game.join("engine.dll").exists());
        backup.finish(&f.game).unwrap();

        // Played with the new version, then back to the old one.
        write(&f.game, "saves/slot1.sav", b"one, further");
        write(&f.game, "saves/slot2.sav", b"two");
        for relative in ["saves/slot1.sav", "saves/slot2.sav"] {
            date(&f.game.join(relative), 60);
        }
        let mut again = Backup::open(&f.backup).unwrap();
        let mut kept = again.roll_back(&f.game, &Silent).unwrap();
        kept.sort();
        assert_eq!(kept, ["saves/slot1.sav", "saves/slot2.sav"]);
        // Started again after an interruption: nothing more happens.
        again.roll_back(&f.game, &Silent).unwrap();
        let mut expected = before;
        expected.insert("saves/slot1.sav".into(), digest(b"one, further"));
        expected.insert("saves/slot2.sav".into(), digest(b"two"));
        assert_eq!(tree(&f.game), expected);
        fs::remove_dir_all(&f.root).unwrap();
    }

    #[test]
    fn a_replacement_cut_at_any_step_brings_the_old_folder_back() {
        for step in 0..4 {
            let f = fixture(&format!("folder-cut-{step}"));
            let backup = if step == 0 {
                // before the folder is set aside
                Backup::create(&f.backup, Backup::new_state(BackupKind::Folder)).unwrap()
            } else {
                Backup::of_folder(&f.backup, &f.game).unwrap()
            };
            if step >= 2 {
                write(&f.game, "Hades.exe", b"MZ half");
            }
            if step == 3 {
                // the restoration itself was cut between its two renames
                move_folder(&f.game, &f.backup.join(SET_ASIDE)).unwrap();
            }
            backup.restore(&f.game, &Silent).unwrap();
            backup.restore(&f.game, &Silent).unwrap();
            assert_eq!(tree(&f.game), f.before, "step {step}");
            fs::remove_dir_all(&f.root).unwrap();
        }
    }

    #[test]
    fn paths_out_of_the_game_are_refused() {
        let f = fixture("escape");
        write(&f.root, "precious.txt", b"keep");
        let mut state = Backup::new_state(BackupKind::Files);
        state.added = vec!["../precious.txt".into()];
        let backup = Backup::create(&f.backup, state).unwrap();
        assert!(matches!(
            backup.restore(&f.game, &Silent),
            Err(InstallError::UnsafePath(_))
        ));
        assert!(f.root.join("precious.txt").exists());
        fs::remove_dir_all(&f.root).unwrap();
    }

    #[test]
    fn contents_are_compared_when_the_disk_tells_no_change() {
        let f = fixture("compare");
        write(&f.root, "a", &[1u8; 3_000_000]);
        write(&f.root, "b", &[1u8; 3_000_000]);
        assert!(same_content(&f.root.join("a"), &f.root.join("b")));
        let mut other = vec![1u8; 3_000_000];
        other[2_500_000] = 2;
        write(&f.root, "c", &other);
        assert!(!same_content(&f.root.join("a"), &f.root.join("c")));
        write(&f.root, "d", &[1u8; 2_999_999]);
        assert!(!same_content(&f.root.join("a"), &f.root.join("d")));
        assert!(!same_content(&f.root.join("d"), &f.root.join("a")));
        assert!(!same_content(&f.root.join("a"), &f.root.join("missing")));
        fs::remove_dir_all(&f.root).unwrap();
    }
}
