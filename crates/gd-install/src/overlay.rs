//! Updates and DLC, applied over the folder of an installed game.
//!
//! Their files often come without a program, and inside folders that are not part of the
//! game (`Update/Hades_Data/…`): the place of the files is found by comparing their paths
//! with the ones of the installed game.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::detect::{self, Detected, InstallerKind};
use crate::fsops;

/// Folder levels of the release that may hold the files of the game.
const MAX_ROOT_DEPTH: usize = 4;
/// Names of the setup programs of an update.
const SETUP_NAMES: [&str; 4] = ["setup", "install", "update", "patch"];
/// Files listed at most among those that are not applied.
const LISTED_FILES: usize = 50;

/// A file of an update and its place in the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFile {
    pub source: PathBuf,
    /// Path in the folder of the game.
    pub relative: PathBuf,
    pub size: u64,
    /// A file of the game is replaced.
    pub replaces: bool,
}

/// How the files of an update are applied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Folder of the release whose content goes into the game.
    pub root: PathBuf,
    pub files: Vec<PlannedFile>,
    /// Files of the release that do not go into the game (paths in the release).
    pub left_out: Vec<String>,
}

fn relative_depth(folder: &Path, root: &Path) -> usize {
    folder
        .strip_prefix(root)
        .map_or(0, |relative| relative.components().count())
}

/// The folder of the release that matches the installed game best: the one whose files
/// exist most often in the game or, when none does, the one whose folders have the names of
/// folders of the game. At equal matches, the highest one.
fn matching_root(content: &Path, files: &[(PathBuf, u64)], game: &Path) -> Option<PathBuf> {
    // The files that only accompany a release (notes, links) prove nothing.
    let names = |path: &Path| !fsops::is_side_file(path);
    let mut common: HashMap<&Path, usize> = HashMap::new();
    for (path, _) in files.iter().filter(|(path, _)| names(path)) {
        for folder in path.ancestors().skip(1) {
            if relative_depth(folder, content) <= MAX_ROOT_DEPTH
                && path
                    .strip_prefix(folder)
                    .is_ok_and(|relative| game.join(relative).is_file())
            {
                *common.entry(folder).or_default() += 1;
            }
            if folder == content {
                break;
            }
        }
    }
    if common.is_empty() {
        for (path, _) in files {
            // the folders above the file, from the release down
            let mut folders: Vec<&Path> = path
                .ancestors()
                .skip(1)
                .take_while(|folder| folder.starts_with(content))
                .collect();
            folders.reverse();
            for pair in folders.windows(2).take(MAX_ROOT_DEPTH + 1) {
                if let [parent, folder] = pair
                    && folder
                        .file_name()
                        .is_some_and(|name| game.join(name).is_dir())
                {
                    *common.entry(parent).or_default() += 1;
                }
            }
        }
    }
    common
        .into_iter()
        .max_by(|(a, count_a), (b, count_b)| {
            count_a
                .cmp(count_b)
                .then_with(|| relative_depth(b, content).cmp(&relative_depth(a, content)))
                .then_with(|| b.cmp(a))
        })
        .map(|(folder, _)| folder.to_path_buf())
}

/// Plans the files of a release (a folder, or one file) over the game. `destination` is the
/// folder of the game chosen by the user; otherwise it is found, and `None` means that
/// nothing in the release matches the game.
pub fn plan(
    content: &Path,
    excluded: &[PathBuf],
    game: &Path,
    destination: Option<&Path>,
) -> Option<Plan> {
    let (top, files) = if content.is_file() {
        let size = std::fs::metadata(content).map_or(0, |metadata| metadata.len());
        (content.parent()?, vec![(content.to_path_buf(), size)])
    } else {
        (content, fsops::list_tree(content, excluded))
    };
    let root = match destination {
        Some(_) if content.is_file() => top.to_path_buf(),
        Some(_) => fsops::unwrapped(top, excluded).0,
        None => matching_root(top, &files, game)?,
    };
    let into = match destination {
        Some(folder) => folder.strip_prefix(game).ok()?.to_path_buf(),
        None => PathBuf::new(),
    };
    let mut plan = Plan {
        root: root.clone(),
        ..Plan::default()
    };
    for (source, size) in files {
        let relative = source
            .strip_prefix(&root)
            .ok()
            .map(|relative| into.join(relative));
        // Notes and links beside the files of the game, unless the game has the same.
        let side_file = fsops::is_side_file(&source) && source.parent() == Some(root.as_path());
        match relative {
            Some(relative) if !side_file || game.join(&relative).is_file() => {
                plan.files.push(PlannedFile {
                    replaces: game.join(&relative).exists(),
                    source,
                    relative,
                    size,
                });
            }
            _ if fsops::is_side_file(&source) => {}
            _ if plan.left_out.len() < LISTED_FILES => {
                plan.left_out
                    .extend(source.strip_prefix(top).ok().map(display));
            }
            _ => {}
        }
    }
    (!plan.files.is_empty()).then_some(plan)
}

fn display(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// A way to apply a release over the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// Files copied into the game.
    Files(Plan),
    /// An installer, a disc image or an archive.
    Entry(Detected),
}

/// The ways to apply a release over the game, best first: an installer, a disc image, the
/// files themselves, then the archives.
pub fn ways(
    content: &Path,
    excluded: &[PathBuf],
    game: &Path,
    destination: Option<&Path>,
) -> Vec<Way> {
    let plan = plan(content, excluded, game, destination);
    // A program that takes the place of a program of the game is not a setup program.
    let part_of_the_game = |entry: &Path| {
        plan.as_ref().is_some_and(|plan| {
            plan.files
                .iter()
                .any(|file| file.replaces && file.source == entry)
        })
    };
    let (archives, others): (Vec<Detected>, Vec<Detected>) =
        detect::candidates_named(content, excluded, &SETUP_NAMES)
            .into_iter()
            .filter(|detected| detected.kind != InstallerKind::Portable)
            .filter(|detected| !part_of_the_game(&detected.entry))
            .partition(|detected| detected.kind.is_archive());
    let files = plan.clone().map(Way::Files);
    let mut ways: Vec<Way> = others.into_iter().map(Way::Entry).collect();
    // The volumes of an archive are not files of the game, wherever the user puts them.
    if destination.is_some() && !archives.is_empty() {
        ways.extend(archives.into_iter().map(Way::Entry));
        ways.extend(files);
    } else {
        ways.extend(files);
        ways.extend(archives.into_iter().map(Way::Entry));
    }
    ways
}

/// Folders beside an installer that hold programs or libraries (`Crack/…`): they are never
/// applied by themselves, the user is told about them.
pub fn beside_installer(content: &Path, installer: &Path, excluded: &[PathBuf]) -> Vec<String> {
    let Some(folder) = installer.parent().filter(|_| content.is_dir()) else {
        return Vec::new();
    };
    fsops::list_tree(content, excluded)
        .into_iter()
        .filter(|(path, _)| path.parent() != Some(folder))
        .filter(|(path, _)| gd_common::files::is_program_file(&path.to_string_lossy()))
        .filter(|(path, _)| !detect::in_not_candidate_folder(content, path))
        .filter_map(|(path, _)| path.strip_prefix(content).ok().map(display))
        .take(LISTED_FILES)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn write(root: &Path, files: &[(&str, &[u8])]) {
        for (relative, content) in files {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }

    /// An installed Unity game and an empty folder for its update.
    fn folders(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("gd-overlay-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let game = root.join("Hollow Knight");
        write(
            &game,
            &[
                ("Hollow Knight.exe", b"MZ"),
                ("UnityPlayer.dll", b"MZ"),
                ("Hollow Knight_Data/level0", b"0"),
                ("Hollow Knight_Data/Managed/Assembly-CSharp.dll", b"MZ"),
                ("readme.txt", b"notes"),
            ],
        );
        let update = root.join("Hollow.Knight.Update.v1.5-GRP");
        fs::create_dir_all(&update).unwrap();
        (game, update)
    }

    fn placed(plan: &Plan) -> Vec<(String, bool)> {
        let mut files: Vec<_> = plan
            .files
            .iter()
            .map(|file| (display(&file.relative), file.replaces))
            .collect();
        files.sort();
        files
    }

    #[test]
    fn the_wrapping_folders_of_an_update_are_not_created_in_the_game() {
        let (game, update) = folders("wrapped");
        write(
            &update,
            &[
                ("Update/Hollow Knight_Data/level0", b"1"),
                ("Update/Hollow Knight_Data/level1", b"1"),
                ("Update/visit.url", b"[InternetShortcut]"),
                ("group.nfo", b"info"),
                ("Bonus/wallpaper.pak", b"x"),
            ],
        );
        let plan = plan(&update, &[], &game, None).unwrap();
        assert_eq!(plan.root, update.join("Update"));
        assert_eq!(
            placed(&plan),
            [
                ("Hollow Knight_Data/level0".to_owned(), true),
                ("Hollow Knight_Data/level1".to_owned(), false)
            ]
        );
        assert_eq!(plan.left_out, ["Bonus/wallpaper.pak"]);
    }

    #[test]
    fn a_program_of_the_game_is_replaced_and_not_run() {
        let (game, update) = folders("program");
        write(&update, &[("Hollow Knight.exe", b"MZ Inno Setup")]);
        let ways = ways(&update, &[], &game, None);
        assert_eq!(ways.len(), 1);
        assert!(matches!(&ways[0], Way::Files(plan) if plan.files[0].replaces));
    }

    #[test]
    fn new_files_go_with_the_folders_of_the_game() {
        let (game, update) = folders("names");
        write(&update, &[("DLC/Hollow Knight_Data/dlc1/data.bin", b"x")]);
        let plan = plan(&update, &[], &game, None).unwrap();
        assert_eq!(
            placed(&plan),
            [("Hollow Knight_Data/dlc1/data.bin".to_owned(), false)]
        );
    }

    #[test]
    fn without_any_match_the_user_chooses_the_folder() {
        let (game, update) = folders("no-match");
        write(
            &update,
            &[
                ("readme.txt", b"other notes"),
                ("Other/mods/data.bin", b"x"),
            ],
        );
        assert_eq!(plan(&update, &[], &game, None), None);
        assert!(ways(&update, &[], &game, None).is_empty());
        let chosen = game.join("Hollow Knight_Data");
        let plan = plan(&update, &[], &game, Some(&chosen)).unwrap();
        assert_eq!(
            placed(&plan),
            [("Hollow Knight_Data/data.bin".to_owned(), false)]
        );
        // a folder that is not in the game is refused
        assert_eq!(super::plan(&update, &[], &game, Some(&update)), None);
    }

    #[test]
    fn a_single_file_replaces_the_one_of_the_game() {
        let (game, update) = folders("single");
        write(
            &update,
            &[("UnityPlayer.dll", b"MZ2"), ("another torrent.dll", b"MZ")],
        );
        let plan = plan(&update.join("UnityPlayer.dll"), &[], &game, None).unwrap();
        assert_eq!(placed(&plan), [("UnityPlayer.dll".to_owned(), true)]);
    }

    #[test]
    fn installers_come_first_and_the_folders_beside_them_are_reported() {
        let (game, update) = folders("installer");
        write(
            &update,
            &[
                ("Patch_1.5.exe", b"MZ unknown engine"),
                ("Crack/Hollow Knight.exe", b"MZ"),
                ("_Redist/vc_redist.x64.exe", b"MZ"),
                ("notes.txt", b"x"),
            ],
        );
        let ways = ways(&update, &[], &game, None);
        let Way::Entry(first) = &ways[0] else {
            panic!("the installer is not first: {ways:?}");
        };
        assert_eq!(first.kind, InstallerKind::OtherInstaller);
        assert_eq!(
            beside_installer(&update, &first.entry, &[]),
            ["Crack/Hollow Knight.exe"]
        );
        assert!(beside_installer(&first.entry, &first.entry, &[]).is_empty());
    }

    #[test]
    fn archives_come_after_the_files_of_the_game() {
        let (game, update) = folders("archive");
        write(&update, &[("update.zip", b"PK\x03\x04")]);
        assert!(matches!(
            ways(&update, &[], &game, None).as_slice(),
            [Way::Entry(Detected {
                kind: InstallerKind::Zip,
                ..
            })]
        ));
        write(
            &update,
            &[("Hollow Knight_Data/Managed/Assembly-CSharp.dll", b"MZ2")],
        );
        let ways = ways(&update, &[], &game, None);
        assert!(matches!(ways[0], Way::Files(_)));
    }
}
