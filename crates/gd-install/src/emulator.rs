//! Old games delivered with the emulator that runs them: DOSBox for the DOS games, ScummVM
//! for the adventure games. The emulator is the program to start, with arguments that name
//! the game: Windows cannot run the programs of the game itself.

use std::fs;
use std::path::{Path, PathBuf};

use crate::executables::{is_excluded, title_score};
use crate::fsops::list_files;
use crate::gog;
use crate::program::is_dos_program;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    DosBox,
    ScummVm,
}

/// An emulator in the folder of a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emulator {
    pub kind: Kind,
    pub program: PathBuf,
}

/// Folder levels searched for the emulator and its configuration.
const DEPTH: usize = 2;
/// Folder levels searched for the DOS program of the game.
const GAME_DEPTH: usize = 4;
/// Largest configuration file read.
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

/// Name parts of the DOSBox configurations that do not start the game: those of the network
/// games and of the settings program.
const OTHER_CONFIGS: [&str; 5] = ["client", "server", "setting", "setup", "network"];
/// Name parts of the DOS programs that do not start the game.
const DOS_HELPERS: [&str; 7] = [
    "sound", "sndset", "config", "dos4gw", "cwsdpmi", "dos32a", "read",
];

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
}

/// Files of the first levels of a folder with an extension.
fn files_with(folder: &Path, extension: &str, depth: usize) -> Vec<PathBuf> {
    list_files(folder, depth, &[])
        .into_iter()
        .map(|(path, _)| path)
        .filter(|path| has_extension(path, extension))
        .collect()
}

/// The emulator delivered with the game of `folder`.
pub fn find(folder: &Path) -> Option<Emulator> {
    files_with(folder, "exe", DEPTH)
        .into_iter()
        .find_map(|program| {
            let kind = match stem(&program).as_str() {
                "scummvm" => Kind::ScummVm,
                name if name.starts_with("dosbox") => Kind::DosBox,
                _ => return None,
            };
            Some(Emulator { kind, program })
        })
}

/// Path of a file of the game as the emulator finds it: it starts in its own folder.
fn from_emulator(root: &Path, emulator: &Emulator, file: &Path) -> Option<String> {
    let folder = emulator.program.parent()?.strip_prefix(root).ok()?;
    let file = file.strip_prefix(root).ok()?;
    let mut path = "..\\".repeat(folder.components().count());
    path.push_str(&file.to_string_lossy().replace('/', "\\"));
    Some(path.trim_end_matches('\\').to_owned())
}

fn read_config(path: &Path) -> String {
    match fs::metadata(path) {
        Ok(metadata) if metadata.len() <= MAX_CONFIG_BYTES => {
            String::from_utf8_lossy(&fs::read(path).unwrap_or_default()).into_owned()
        }
        _ => String::new(),
    }
}

/// Whether a DOSBox configuration runs something when it starts.
fn runs_something(config: &Path) -> bool {
    read_config(config)
        .lines()
        .map(str::trim)
        .skip_while(|line| !line.eq_ignore_ascii_case("[autoexec]"))
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .any(|line| {
            !line.is_empty() && !line.starts_with('#') && !line.eq_ignore_ascii_case("@echo off")
        })
}

/// DOSBox configurations that start the game: the general one, then the one of the game
/// (GOG: `dosboxBLOOD.conf` and `dosboxBLOOD_single.conf`).
fn dosbox_configs(root: &Path, title: &str) -> Vec<PathBuf> {
    let configs: Vec<PathBuf> = files_with(root, "conf", DEPTH)
        .into_iter()
        .filter(|path| {
            let name = stem(path);
            !OTHER_CONFIGS.iter().any(|part| name.contains(part))
        })
        .collect();
    let single = configs.iter().find(|path| stem(path).ends_with("_single"));
    let of_game = single.or_else(|| {
        configs
            .iter()
            .filter(|path| runs_something(path))
            .max_by_key(|path| title_score(title, stem(path).trim_start_matches("dosbox")))
    });
    let Some(of_game) = of_game else {
        return Vec::new();
    };
    let general = stem(of_game).trim_end_matches("_single").to_owned();
    configs
        .iter()
        .find(|path| {
            *path != of_game
                && (stem(path) == general || (single.is_none() && stem(path) == "dosbox"))
        })
        .into_iter()
        .chain([of_game])
        .cloned()
        .collect()
}

/// DOS program that starts the game.
fn dos_program(root: &Path, title: &str) -> Option<PathBuf> {
    let programs = files_with(root, "exe", GAME_DEPTH)
        .into_iter()
        .filter(|path| is_dos_program(path))
        .chain(files_with(root, "com", GAME_DEPTH));
    programs
        .filter(|path| {
            let name = stem(path);
            path.strip_prefix(root)
                .is_ok_and(|relative| !is_excluded(relative))
                && !DOS_HELPERS.iter().any(|part| name.contains(part))
        })
        .max_by_key(|path| {
            let size = fs::metadata(path).map_or(0, |metadata| metadata.len());
            (title_score(title, &stem(path)), size)
        })
}

fn dosbox_arguments(root: &Path, title: &str, emulator: &Emulator) -> Option<String> {
    // the other versions of DOSBox have no separate console
    let quiet = if stem(&emulator.program) == "dosbox" {
        " -noconsole"
    } else {
        ""
    };
    let configs: Vec<String> = dosbox_configs(root, title)
        .iter()
        .filter_map(|config| from_emulator(root, emulator, config))
        .map(|config| format!("-conf \"{config}\""))
        .collect();
    if !configs.is_empty() {
        return Some(format!("{}{quiet} -c exit", configs.join(" ")));
    }
    let program = from_emulator(root, emulator, &dos_program(root, title)?)?;
    Some(format!("\"{program}\"{quiet} -exit"))
}

/// Name of the game in a ScummVM configuration: its first section with a `gameid`.
fn scummvm_target(config: &Path) -> Option<String> {
    let mut section = None;
    for line in read_config(config).lines().map(str::trim) {
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            section = Some(name.to_owned());
        } else if line.to_lowercase().starts_with("gameid") {
            return section;
        }
    }
    None
}

fn scummvm_arguments(root: &Path, emulator: &Emulator) -> Option<String> {
    let configured = files_with(root, "ini", DEPTH)
        .into_iter()
        .find_map(|config| Some((scummvm_target(&config)?, config)));
    if let Some((target, config)) = configured {
        let config = from_emulator(root, emulator, &config)?;
        return Some(format!("-c \"{config}\" {target}"));
    }
    let folder = from_emulator(root, emulator, root)?;
    let folder = if folder.is_empty() { "." } else { &folder };
    Some(format!("--path=\"{folder}\" --auto-detect"))
}

/// Arguments with which the emulator starts the game: those of the GOG installer when it left
/// them, else its configuration files, else the program of the game.
pub fn arguments(root: &Path, title: &str, emulator: &Emulator) -> Option<String> {
    gog::play_arguments(root, &emulator.program).or_else(|| match emulator.kind {
        Kind::DosBox => dosbox_arguments(root, title, emulator),
        Kind::ScummVm => scummvm_arguments(root, emulator),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::{InstallerKind, detect};
    use crate::executables::find_executables_with;
    use crate::testing::{dos_program_bytes, tree, windows_program_bytes};

    /// Folder of a DOS game: its programs, its settings program and DOSBox.
    fn dos_game(name: &str, others: &[(&str, &str)]) -> PathBuf {
        let dir = tree(name, &[]);
        fs::create_dir_all(dir.join("DOSBOX")).unwrap();
        fs::write(dir.join("DOSBOX/DOSBox.exe"), windows_program_bytes()).unwrap();
        for program in ["BLOOD.EXE", "SETUP.EXE", "SETSOUND.EXE"] {
            fs::write(dir.join(program), dos_program_bytes()).unwrap();
        }
        for (path, text) in others {
            fs::write(dir.join(path), text).unwrap();
        }
        dir
    }

    /// Program and arguments chosen for the game "Blood".
    fn chosen(dir: &Path) -> (String, Option<String>) {
        let selection = find_executables_with(dir, "Blood", |_| Some(true));
        assert!(!selection.ambiguous);
        let best = selection.best().unwrap();
        (best.relative.clone(), best.arguments.clone())
    }

    #[test]
    fn the_settings_program_of_a_dos_game_is_not_its_installer() {
        let dir = dos_game("dos-setup", &[]);
        let found = detect(&dir, &[]).unwrap();
        assert_eq!(
            (found.kind, found.entry),
            (InstallerKind::Portable, dir.clone())
        );
        let selection = find_executables_with(&dir, "Blood", |_| Some(true));
        assert_eq!(selection.candidates.len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dosbox_starts_with_the_configuration_of_the_game() {
        let autoexec = "[sdl]\nfullscreen=true\n[autoexec]\n# lines\nmount C ..\nBLOOD.EXE\n";
        let gog = dos_game(
            "dos-gog",
            &[
                ("dosboxBLOOD.conf", "[sdl]\n[autoexec]\n# nothing\n"),
                ("dosboxBLOOD_single.conf", autoexec),
                ("dosboxBLOOD_client.conf", autoexec),
                ("dosboxBLOOD_settings.conf", autoexec),
            ],
        );
        let program = "DOSBOX/DOSBox.exe".to_owned();
        assert_eq!(
            chosen(&gog),
            (
                program.clone(),
                Some(r#"-conf "..\dosboxBLOOD.conf" -conf "..\dosboxBLOOD_single.conf" -noconsole -c exit"#.into())
            )
        );
        let one = dos_game(
            "dos-one",
            &[("blood.conf", autoexec), ("video.conf", "[sdl]")],
        );
        assert_eq!(
            chosen(&one),
            (
                program.clone(),
                Some(r#"-conf "..\blood.conf" -noconsole -c exit"#.into())
            )
        );
        let none = dos_game("dos-none", &[]);
        assert_eq!(
            chosen(&none),
            (program, Some(r#""..\BLOOD.EXE" -noconsole -exit"#.into()))
        );
        for dir in [gog, one, none] {
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn the_gog_installer_tells_how_to_start_the_game() {
        let info = r#"{"gameId":"1","rootGameId":"1","playTasks":[
            {"path":"DOSBOX\\GOGDOSConfig.exe","arguments":"x"},
            {"isPrimary":true,"path":"DOSBOX\\DOSBOX.exe","workingDir":"DOSBOX","arguments":"-conf \"..\\b.conf\" -c exit"}]}"#;
        let dir = dos_game("dos-info", &[("goggame-1.info", info)]);
        assert_eq!(
            chosen(&dir).1.as_deref(),
            Some(r#"-conf "..\b.conf" -c exit"#)
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_windows_version_of_the_game_is_preferred_to_the_emulator() {
        let dir = dos_game("dos-port", &[]);
        // Windows ignores the case of the names: not `Blood.exe`, beside `BLOOD.EXE`
        fs::write(dir.join("BloodGL.exe"), windows_program_bytes()).unwrap();
        assert_eq!(chosen(&dir), ("BloodGL.exe".to_owned(), None));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scummvm_starts_with_the_game() {
        let dir = tree("scummvm", &[]);
        fs::create_dir_all(dir.join("ScummVM")).unwrap();
        fs::write(dir.join("ScummVM/scummvm.exe"), windows_program_bytes()).unwrap();
        fs::write(dir.join("SKY.DSK"), "data").unwrap();
        let program = "ScummVM/scummvm.exe".to_owned();
        assert_eq!(
            chosen(&dir),
            (program.clone(), Some(r#"--path=".." --auto-detect"#.into()))
        );
        let config = "[scummvm]\nfullscreen=true\n\n[sky]\ngameid=sky\npath=..\n";
        fs::write(dir.join("beneath.ini"), config).unwrap();
        assert_eq!(
            chosen(&dir),
            (program, Some(r#"-c "..\beneath.ini" sky"#.into()))
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
