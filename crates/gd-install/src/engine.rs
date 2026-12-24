//! Game engine recognised by the files of a game folder.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::emulator;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Unity,
    Unreal,
    Godot,
    GameMaker,
    /// RPG Maker MV and MZ: a web page shown by NW.js.
    RpgMakerMv,
    /// RPG Maker XP, VX and VX Ace.
    RpgMakerRgss,
    NwJs,
    Electron,
    RenPy,
    /// Java program delivered with its runtime (LibGDX…).
    Java,
    DosBox,
    ScummVm,
}

impl Engine {
    pub fn as_str(self) -> &'static str {
        match self {
            Engine::Unity => "unity",
            Engine::Unreal => "unreal",
            Engine::Godot => "godot",
            Engine::GameMaker => "gamemaker",
            Engine::RpgMakerMv => "rpgmaker_mv",
            Engine::RpgMakerRgss => "rpgmaker_rgss",
            Engine::NwJs => "nwjs",
            Engine::Electron => "electron",
            Engine::RenPy => "renpy",
            Engine::Java => "java",
            Engine::DosBox => "dosbox",
            Engine::ScummVm => "scummvm",
        }
    }
}

/// Largest number of programs whose end is read to find the data of a Godot game.
const MAX_GODOT_PROGRAMS: usize = 5;
/// Mark at the end of a program that holds the data of a Godot game.
const GODOT_MARK: &[u8] = b"GDPC";

/// The engine of the game in `folder`, by its markers.
pub fn find(folder: &Path) -> Option<Engine> {
    let names: Vec<(String, bool)> = fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| {
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            (entry.file_name().to_string_lossy().to_lowercase(), is_dir)
        })
        .collect();
    let has_file = |name: &str| names.iter().any(|(n, dir)| n == name && !dir);
    let has_dir = |name: &str| names.iter().any(|(n, dir)| n == name && *dir);
    let ends_with = |end: &str, is_dir: bool| {
        names
            .iter()
            .any(|(name, dir)| *dir == is_dir && name.ends_with(end))
    };
    let holds = |relative: &str| {
        relative
            .split('/')
            .fold(folder.to_path_buf(), |path, part| path.join(part))
            .exists()
    };
    let rpg_maker_script = [
        "www/js/rpg_core.js",
        "js/rpg_core.js",
        "js/rmmz_core.js",
        "www/js/rmmz_core.js",
    ];
    let rgss = |name: &str| {
        (name.starts_with("rgss") && name.ends_with(".dll"))
            || [".rgssad", ".rgss2a", ".rgss3a"]
                .iter()
                .any(|end| name.ends_with(end))
    };
    let engine = if (has_file("unityplayer.dll") && ends_with("_data", true))
        || has_dir("monobleedingedge")
    {
        Engine::Unity
    } else if rpg_maker_script.into_iter().any(holds) {
        Engine::RpgMakerMv
    } else if has_file("nw.dll") || has_file("nw.pak") {
        Engine::NwJs
    } else if holds("resources/app.asar") || holds("resources/app/package.json") {
        Engine::Electron
    } else if has_dir("renpy") && has_dir("game") {
        Engine::RenPy
    } else if names.iter().any(|(name, dir)| !dir && rgss(name)) {
        Engine::RpgMakerRgss
    } else if has_dir("engine") {
        Engine::Unreal
    } else if ends_with(".pck", false) {
        Engine::Godot
    } else if has_file("data.win") {
        Engine::GameMaker
    } else if ends_with(".jar", false) || (has_java(&names) && holds_jar(folder)) {
        Engine::Java
    } else if let Some(emulator) = emulator::find(folder) {
        match emulator.kind {
            emulator::Kind::DosBox => Engine::DosBox,
            emulator::Kind::ScummVm => Engine::ScummVm,
        }
    } else if is_godot_in_one_file(folder) {
        Engine::Godot
    } else {
        return None;
    };
    Some(engine)
}

/// Whether the folder has a Java runtime of its own.
fn has_java(names: &[(String, bool)]) -> bool {
    names.iter().any(|(name, dir)| {
        *dir && ["jre", "jdk", "java"]
            .iter()
            .any(|start| name.starts_with(start))
    })
}

/// Whether a sub-folder holds a Java archive (`lib\game.jar`, `app\game.jar`).
fn holds_jar(folder: &Path) -> bool {
    crate::fsops::list_files(folder, 2, &[])
        .iter()
        .any(|(path, _)| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("jar"))
        })
}

/// Whether a program of the folder is a Godot game in a single file.
fn is_godot_in_one_file(folder: &Path) -> bool {
    crate::fsops::list_files(folder, 1, &[])
        .iter()
        .filter(|(path, _)| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
        })
        .take(MAX_GODOT_PROGRAMS)
        .any(|(path, _)| holds_godot_data(path))
}

/// Whether the data of a Godot game follow the program in the same file.
fn holds_godot_data(program: &Path) -> bool {
    let read = || -> std::io::Result<[u8; 4]> {
        let mut file = File::open(program)?;
        file.seek(SeekFrom::End(-(GODOT_MARK.len() as i64)))?;
        let mut mark = [0u8; GODOT_MARK.len()];
        file.read_exact(&mut mark)?;
        Ok(mark)
    };
    read().is_ok_and(|mark| mark == GODOT_MARK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executables::find_executables_with;
    use crate::testing::tree;

    /// Files of a game, with their size.
    type Files = &'static [(&'static str, usize)];

    /// Engine, and program chosen for a game named "Lost Isle".
    fn engine_and_program(name: &str, files: &[(&str, usize)]) -> (Option<&'static str>, String) {
        let dir = tree(name, files);
        let selection = find_executables_with(&dir, "Lost Isle", |_| Some(true));
        let program = selection.best().map(|exe| exe.relative.clone());
        let engine = find(&dir).map(Engine::as_str);
        fs::remove_dir_all(&dir).unwrap();
        (engine, program.unwrap_or_default())
    }

    #[test]
    fn each_engine_is_recognised_and_the_right_program_is_chosen() {
        const MB: usize = 1024 * 1024;
        let cases: &[(&str, Files, &str)] = &[
            (
                "unity",
                &[
                    ("Lost Isle.exe", MB),
                    ("UnityPlayer.dll", 9),
                    ("Lost Isle_Data/a", 9),
                    ("UnityCrashHandler64.exe", 2 * MB),
                ],
                "Lost Isle.exe",
            ),
            (
                "unreal",
                &[
                    ("LostIsle.exe", MB),
                    ("Engine/Binaries/Win64/CrashReportClient.exe", 9 * MB),
                    (
                        "LostIsle/Binaries/Win64/LostIsle-Win64-Shipping.exe",
                        9 * MB,
                    ),
                ],
                "LostIsle.exe",
            ),
            (
                "godot",
                &[("LostIsle.exe", 2 * MB), ("LostIsle.pck", 9)],
                "LostIsle.exe",
            ),
            (
                "gamemaker",
                &[("Lost Isle.exe", MB), ("data.win", 9)],
                "Lost Isle.exe",
            ),
            (
                "rpgmaker_mv",
                &[
                    ("Game.exe", 2 * MB),
                    ("nw.dll", 9),
                    ("notification_helper.exe", MB),
                    ("www/js/rpg_core.js", 9),
                ],
                "Game.exe",
            ),
            (
                "rpgmaker_mv",
                &[
                    ("Game.exe", 2 * MB),
                    ("nw.dll", 9),
                    ("nwjc.exe", 3 * MB),
                    ("js/rmmz_core.js", 9),
                ],
                "Game.exe",
            ),
            (
                "rpgmaker_rgss",
                &[("Game.exe", MB), ("Game.rgss3a", 9), ("Game.ini", 9)],
                "Game.exe",
            ),
            (
                "nwjs",
                &[
                    ("LostIsle.exe", 2 * MB),
                    ("nw.dll", 9),
                    ("package.nw", 9),
                    ("chromedriver.exe", 9 * MB),
                ],
                "LostIsle.exe",
            ),
            (
                "electron",
                &[
                    ("Lost Isle.exe", 9 * MB),
                    ("resources/app.asar", 9),
                    ("resources/elevate.exe", MB),
                    ("Uninstall Lost Isle.exe", MB),
                ],
                "Lost Isle.exe",
            ),
            (
                "renpy",
                &[
                    ("LostIsle.exe", MB),
                    ("LostIsle-32.exe", MB),
                    ("renpy/a.py", 9),
                    ("game/a.rpyc", 9),
                    ("lib/py3-windows-x86_64/pythonw.exe", MB),
                ],
                "LostIsle.exe",
            ),
            (
                "java",
                &[
                    ("LostIsle.exe", MB),
                    ("desktop-1.0.jar", 9),
                    ("jre/bin/java.exe", MB),
                    ("jre/bin/javaw.exe", MB),
                ],
                "LostIsle.exe",
            ),
            (
                "java",
                &[
                    ("LostIsle.exe", MB),
                    ("lib/game.jar", 9),
                    ("jre17/bin/java.exe", MB),
                ],
                "LostIsle.exe",
            ),
        ];
        for (engine, files, program) in cases {
            assert_eq!(
                engine_and_program(&format!("engine-{engine}"), files),
                (Some(*engine), (*program).to_owned()),
                "{engine}"
            );
        }
        assert_eq!(
            engine_and_program("engine-none", &[("LostIsle.exe", MB)]).0,
            None
        );
    }

    #[test]
    fn a_godot_game_in_one_file_is_recognised_without_its_console_program() {
        let dir = tree("engine-single", &[("LostIsle.console.exe", 9)]);
        let mut program = vec![0u8; 4096];
        program.extend_from_slice(&4096u64.to_le_bytes());
        program.extend_from_slice(GODOT_MARK);
        fs::write(dir.join("LostIsle.exe"), &program).unwrap();
        assert_eq!(find(&dir), Some(Engine::Godot));
        let selection = find_executables_with(&dir, "Lost Isle", |_| None);
        assert_eq!(selection.best().unwrap().relative, "LostIsle.exe");
        assert_eq!(selection.candidates.len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
