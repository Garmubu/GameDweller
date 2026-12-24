//! What a game needs that is not in its folder: the Visual C++ libraries and the old DirectX
//! ones, which Windows does not include, and the anti-cheat programs, which rarely work in a
//! sandbox.
//!
//! The need comes from the libraries that the program of the game loads when it starts, and
//! those loaded by the libraries of its own folder. A game that loads one later, without
//! naming it in its program, is not seen.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::engine::{self, Engine};
use crate::executables::is_excluded;
use crate::fsops::list_tree;
use crate::program;

/// A component that Microsoft distributes apart from Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Prerequisite {
    /// Visual C++ 2015 and later, for the 64-bit programs.
    VisualCppX64,
    /// The same for the 32-bit programs.
    VisualCppX86,
    /// The DirectX libraries of the games of 2005 to 2010 (`d3dx9_43.dll`, `xinput1_3.dll`…).
    #[serde(rename = "directx")]
    DirectX,
}

/// Libraries of Visual C++ 2015 and later. The debug versions (`msvcp140d.dll`) are never
/// distributed.
const VISUAL_CPP: [&str; 16] = [
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "vcruntime140_threads.dll",
    "msvcp140.dll",
    "msvcp140_1.dll",
    "msvcp140_2.dll",
    "msvcp140_atomic_wait.dll",
    "msvcp140_codecvt_ids.dll",
    "concrt140.dll",
    "vccorlib140.dll",
    "vcomp140.dll",
    "vcamp140.dll",
    "mfc140.dll",
    "mfc140u.dll",
    "mfcm140.dll",
    "mfcm140u.dll",
];
/// Major version of the linker of Visual C++ 2015 and later.
const VISUAL_CPP_LINKER: u8 = 14;

/// Libraries of the last DirectX package (June 2010), with their first and last numbers.
/// `d3dcompiler_47`, `xinput1_4` and `xaudio2_8` belong to Windows.
const DIRECTX: [(&str, u32, u32); 11] = [
    ("d3dx9_", 24, 43),
    ("d3dx10_", 33, 43),
    ("d3dx11_", 42, 43),
    ("d3dcompiler_", 33, 43),
    ("d3dcsx_", 42, 43),
    ("xinput1_", 1, 3),
    ("xaudio2_", 0, 7),
    ("x3daudio1_", 0, 7),
    ("xapofx1_", 0, 5),
    ("xactengine2_", 0, 10),
    ("xactengine3_", 0, 7),
];

/// Libraries that tell whether the DirectX package is installed.
const DIRECTX_SIGNS: [&str; 3] = ["d3dx9_43.dll", "xinput1_3.dll", "x3daudio1_7.dll"];

/// Names that stand for libraries of Windows itself, without a file of this name.
const API_SETS: [&str; 2] = ["api-ms-", "ext-ms-"];
/// Older Visual C++ libraries, found by Windows in a folder of their own.
const SIDE_BY_SIDE: [&str; 2] = ["80", "90"];
/// Libraries of the folder of the game whose needs are read at most.
const MAX_OWN_LIBRARIES: usize = 200;

impl Prerequisite {
    /// The component a library belongs to.
    fn of(library: &str, is_x64: bool) -> Option<Self> {
        if VISUAL_CPP.contains(&library) {
            return Some(Self::visual_cpp(is_x64));
        }
        let stem = library.strip_suffix(".dll")?;
        let is_directx = stem == "d3dx10"
            || DIRECTX.iter().any(|(prefix, first, last)| {
                stem.strip_prefix(prefix)
                    .and_then(|number| number.parse::<u32>().ok())
                    .is_some_and(|number| (*first..=*last).contains(&number))
            });
        is_directx.then_some(Self::DirectX)
    }

    pub fn visual_cpp(is_x64: bool) -> Self {
        if is_x64 {
            Self::VisualCppX64
        } else {
            Self::VisualCppX86
        }
    }
}

/// The installer of a component, on the site of Microsoft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Installer {
    pub url: &'static str,
    pub file_name: &'static str,
    /// Arguments that install without a window.
    pub arguments: &'static str,
}

/// How an installer ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Installed {
    Done,
    /// Windows must restart to finish the installation.
    RestartNeeded,
}

impl Installer {
    /// Reads the exit code of the installer; `None` for an error.
    pub fn outcome(code: u32) -> Option<Installed> {
        /// `ERROR_PRODUCT_VERSION`: the same version, or a newer one, is installed.
        const NEWER_INSTALLED: u32 = 1638;
        /// `ERROR_SUCCESS_REBOOT_INITIATED` and `ERROR_SUCCESS_REBOOT_REQUIRED`.
        const RESTART: [u32; 2] = [1641, 3010];
        match code {
            0 | NEWER_INSTALLED => Some(Installed::Done),
            code if RESTART.contains(&code) => Some(Installed::RestartNeeded),
            _ => None,
        }
    }
}

impl Prerequisite {
    /// The installer that Microsoft publishes at a fixed address.
    pub fn installer(self) -> Installer {
        const SILENT: &str = "/install /quiet /norestart";
        match self {
            Self::VisualCppX64 => Installer {
                url: "https://aka.ms/vc14/vc_redist.x64.exe",
                file_name: "vc_redist.x64.exe",
                arguments: SILENT,
            },
            Self::VisualCppX86 => Installer {
                url: "https://aka.ms/vc14/vc_redist.x86.exe",
                file_name: "vc_redist.x86.exe",
                arguments: SILENT,
            },
            Self::DirectX => Installer {
                url: "https://download.microsoft.com/download/1/7/1/1718CCC4-6315-4D8E-9543-8E28A4E18C4C/dxwebsetup.exe",
                file_name: "dxwebsetup.exe",
                arguments: "/Q",
            },
        }
    }
}

/// A component used by a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Need {
    pub prerequisite: Prerequisite,
    /// The libraries of the component that the game loads.
    pub libraries: BTreeSet<String>,
    /// Those of a 64-bit program, else of a 32-bit one.
    pub is_x64: bool,
    /// Version of Visual C++ that built the game: its libraries must not be older.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<Version>,
}

/// Version of Visual C++: `14.38`.
pub type Version = (u32, u32);

/// Why a component keeps a game from running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lack {
    Missing,
    /// Older than the program of the game: it may lack functions.
    Outdated,
}

/// A component to install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lacking {
    pub prerequisite: Prerequisite,
    pub reason: Lack,
    /// Installed and required versions of an outdated component.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<String>,
}

impl Lacking {
    pub fn missing(prerequisite: Prerequisite) -> Self {
        Self {
            prerequisite,
            reason: Lack::Missing,
            installed: None,
            required: None,
        }
    }
}

/// What a game needs, and what this computer lacks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Requirements {
    pub needs: Vec<Need>,
    /// Among the needs, what was lacking when they were read.
    pub lacking: Vec<Lacking>,
    /// Other libraries found neither with the game nor in Windows.
    pub unknown: Vec<String>,
    pub anti_cheat: Option<AntiCheat>,
}

/// Anti-cheat programs that rarely work in a sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AntiCheat {
    EasyAntiCheat,
    BattlEye,
}

/// The libraries installed on this computer.
#[derive(Debug, Clone, Default)]
pub struct System {
    /// System folder of the 64-bit programs, then of the 32-bit ones.
    folders: [PathBuf; 2],
    /// Installed versions of Visual C++, in the same order.
    visual_cpp: [Option<Version>; 2],
    /// Other folders where Windows looks for libraries.
    others: Vec<PathBuf>,
}

impl System {
    fn folder(&self, is_x64: bool) -> &Path {
        &self.folders[usize::from(!is_x64)]
    }

    fn has(&self, library: &str, is_x64: bool) -> bool {
        self.folder(is_x64).join(library).is_file()
    }

    /// Whether Windows finds a library that is not in the folder of the game.
    fn finds(&self, library: &str, is_x64: bool) -> bool {
        API_SETS.iter().any(|prefix| library.starts_with(prefix))
            || self.has(library, is_x64)
            || self
                .others
                .iter()
                .any(|folder| folder.join(library).is_file())
    }

    /// Why a need is not met, if it is not.
    fn lack(&self, need: &Need) -> Option<Lacking> {
        if !need
            .libraries
            .iter()
            .all(|library| self.has(library, need.is_x64))
        {
            return Some(Lacking::missing(need.prerequisite));
        }
        let required = need.version?;
        let installed = self.visual_cpp[usize::from(!need.is_x64)]?;
        let text = |(major, minor): Version| Some(format!("{major}.{minor}"));
        (installed < required).then(|| Lacking {
            reason: Lack::Outdated,
            installed: text(installed),
            required: text(required),
            ..Lacking::missing(need.prerequisite)
        })
    }

    /// The needs that are not met.
    pub fn lacking(&self, needs: &[Need]) -> Vec<Lacking> {
        let mut list: Vec<Lacking> = needs.iter().filter_map(|need| self.lack(need)).collect();
        list.dedup_by_key(|lacking| lacking.prerequisite);
        list
    }

    /// Whether a component is installed, whatever the game.
    pub fn has_prerequisite(&self, prerequisite: Prerequisite) -> bool {
        match prerequisite {
            Prerequisite::VisualCppX64 => self.has("vcruntime140.dll", true),
            Prerequisite::VisualCppX86 => self.has("vcruntime140.dll", false),
            Prerequisite::DirectX => DIRECTX_SIGNS
                .iter()
                .all(|library| self.has(library, true) && self.has(library, false)),
        }
    }
}

/// The programs of a game whose libraries are read: the one that starts it and, for Unreal,
/// the real program, which the first one launches.
fn programs(folder: &Path, executable: &Path, tree: &[(PathBuf, u64)]) -> Vec<PathBuf> {
    let mut programs = vec![executable.to_path_buf()];
    if engine::find(folder) == Some(Engine::Unreal) {
        programs.extend(
            tree.iter()
                .map(|(path, _)| path)
                .filter(|path| *path != executable)
                .filter(|path| {
                    let relative = path.strip_prefix(folder).unwrap_or(path);
                    let lower = relative.to_string_lossy().to_lowercase();
                    lower.ends_with("-shipping.exe") && !is_excluded(relative)
                })
                .cloned(),
        );
    }
    programs
}

/// Reads what a game needs, and what `system` lacks.
pub fn requirements(folder: &Path, executable: &Path, system: &System) -> Requirements {
    let tree = list_tree(folder, &[]);
    let mut needs: BTreeMap<(Prerequisite, bool), Need> = BTreeMap::new();
    let mut unknown = BTreeSet::new();
    for program in programs(folder, executable, &tree) {
        // Windows looks for a library beside the program first.
        let own: BTreeMap<String, PathBuf> = tree
            .iter()
            .filter(|(path, _)| path.parent() == program.parent())
            .filter_map(|(path, _)| {
                let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
                name.ends_with(".dll").then(|| (name, path.clone()))
            })
            .collect();
        let mut seen: BTreeSet<PathBuf> = BTreeSet::from([program.clone()]);
        let mut waiting = vec![program];
        while let Some(path) = waiting.pop() {
            let Ok(file) = program::read(&path) else {
                continue;
            };
            for library in &file.libraries {
                if let Some(path) = own.get(library) {
                    if seen.len() < MAX_OWN_LIBRARIES && seen.insert(path.clone()) {
                        waiting.push(path.clone());
                    }
                    continue;
                }
                let Some(prerequisite) = Prerequisite::of(library, file.is_x64) else {
                    let stem = library.trim_end_matches(".dll").trim_end_matches('u');
                    let is_side_by_side = SIDE_BY_SIDE.iter().any(|end| stem.ends_with(end));
                    if !is_side_by_side && !system.finds(library, file.is_x64) {
                        unknown.insert(library.clone());
                    }
                    continue;
                };
                let need = needs
                    .entry((prerequisite, file.is_x64))
                    .or_insert_with(|| Need {
                        prerequisite,
                        libraries: BTreeSet::new(),
                        is_x64: file.is_x64,
                        version: None,
                    });
                need.libraries.insert(library.clone());
                let (major, minor) = file.linker;
                if prerequisite != Prerequisite::DirectX && major == VISUAL_CPP_LINKER {
                    let version = (u32::from(major), u32::from(minor));
                    need.version = need.version.max(Some(version));
                }
            }
        }
    }
    let needs: Vec<Need> = needs.into_values().collect();
    Requirements {
        lacking: system.lacking(&needs),
        needs,
        unknown: unknown.into_iter().collect(),
        anti_cheat: anti_cheat_in(folder, &tree),
    }
}

fn anti_cheat_in(folder: &Path, tree: &[(PathBuf, u64)]) -> Option<AntiCheat> {
    tree.iter().find_map(|(path, _)| {
        let parent = path.strip_prefix(folder).unwrap_or(path).parent()?;
        parent.components().find_map(|part| match part {
            Component::Normal(name) => match name.to_string_lossy().to_lowercase().as_str() {
                "easyanticheat" => Some(AntiCheat::EasyAntiCheat),
                "battleye" => Some(AntiCheat::BattlEye),
                _ => None,
            },
            _ => None,
        })
    })
}

/// The anti-cheat program delivered with a game, found by its folder.
pub fn anti_cheat(folder: &Path) -> Option<AntiCheat> {
    anti_cheat_in(folder, &list_tree(folder, &[]))
}

#[cfg(windows)]
impl System {
    /// This computer, or the box when it is read by the probe.
    pub fn current() -> Option<Self> {
        let windows = PathBuf::from(std::env::var_os("SystemRoot")?);
        let version = |architecture: &str| {
            [r"SOFTWARE", r"SOFTWARE\WOW6432Node"]
                .iter()
                .filter_map(|root| {
                    let key = windows_registry::LOCAL_MACHINE
                        .open(format!(
                            r"{root}\Microsoft\VisualStudio\14.0\VC\Runtimes\{architecture}"
                        ))
                        .ok()?;
                    if key.get_u32("Installed").ok()? != 1 {
                        return None;
                    }
                    Some((key.get_u32("Major").ok()?, key.get_u32("Minor").ok()?))
                })
                .max()
        };
        let mut others = vec![windows.clone()];
        if let Some(path) = std::env::var_os("PATH") {
            others.extend(std::env::split_paths(&path));
        }
        Some(Self {
            visual_cpp: [version("x64"), version("x86")],
            folders: [windows.join("System32"), windows.join("SysWOW64")],
            others,
        })
    }
}

#[cfg(not(windows))]
impl System {
    /// The components only exist on Windows.
    pub fn current() -> Option<Self> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::testing::{program, tree};

    /// A computer with some libraries, and the installed version of Visual C++.
    fn system(name: &str, x64: &[&str], x86: &[&str], version: Option<Version>) -> System {
        let files: Vec<(String, usize)> = x64
            .iter()
            .map(|file| (format!("System32/{file}"), 1))
            .chain(x86.iter().map(|file| (format!("SysWOW64/{file}"), 1)))
            .collect();
        let files: Vec<(&str, usize)> = files.iter().map(|(p, s)| (p.as_str(), *s)).collect();
        let dir = tree(&format!("system-{name}"), &files);
        System {
            folders: [dir.join("System32"), dir.join("SysWOW64")],
            visual_cpp: [version, version],
            others: Vec::new(),
        }
    }

    /// A game made of programs, given with the libraries they load.
    fn game(name: &str, files: &[(&str, Vec<u8>)]) -> PathBuf {
        let dir = tree(name, &[]);
        for (relative, content) in files {
            let path = dir.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        dir
    }

    fn lacking(list: &[Lacking]) -> Vec<(Prerequisite, Lack)> {
        list.iter()
            .map(|lacking| (lacking.prerequisite, lacking.reason))
            .collect()
    }

    #[test]
    fn libraries_belong_to_their_component() {
        let of = |library| Prerequisite::of(library, true);
        assert_eq!(of("msvcp140.dll"), Some(Prerequisite::VisualCppX64));
        assert_eq!(
            Prerequisite::of("vcruntime140.dll", false),
            Some(Prerequisite::VisualCppX86)
        );
        for library in [
            "d3dx9_43.dll",
            "d3dx9_24.dll",
            "d3dx10.dll",
            "d3dx10_42.dll",
            "xinput1_3.dll",
            "x3daudio1_7.dll",
            "xaudio2_7.dll",
            "d3dcompiler_43.dll",
        ] {
            assert_eq!(of(library), Some(Prerequisite::DirectX), "{library}");
        }
        for library in [
            "msvcp140d.dll",
            "ucrtbase.dll",
            "d3dcompiler_47.dll",
            "xinput1_4.dll",
            "xinput9_1_0.dll",
            "xaudio2_8.dll",
            "d3d11.dll",
            "d3dx9_43",
            "d3dx9_.dll",
        ] {
            assert_eq!(of(library), None, "{library}");
        }
    }

    #[test]
    fn missing_components_are_found_through_the_libraries_of_the_game() {
        let dir = game(
            "prerequisites-missing",
            &[
                (
                    "Game.exe",
                    program(true, (14, 29), &["KERNEL32.dll", "PhysX3.dll"]),
                ),
                (
                    "physx3.dll",
                    program(true, (14, 38), &["MSVCP140.dll", "d3dx9_43.dll"]),
                ),
                // not loaded by the game
                ("Tool.exe", program(false, (14, 0), &["msvcp140.dll"])),
            ],
        );
        let system = system("missing", &["kernel32.dll"], &[], None);
        let found = requirements(&dir, &dir.join("Game.exe"), &system);
        assert_eq!(
            lacking(&found.lacking),
            [
                (Prerequisite::VisualCppX64, Lack::Missing),
                (Prerequisite::DirectX, Lack::Missing)
            ]
        );
        assert_eq!(found.needs[0].version, Some((14, 38)));
        assert_eq!(found.unknown, Vec::<String>::new());
        assert_eq!(found.anti_cheat, None);
    }

    #[test]
    fn a_library_delivered_with_the_game_is_not_missing() {
        let dir = game(
            "prerequisites-local",
            &[
                ("bin/Game.exe", program(true, (14, 38), &["msvcp140.dll"])),
                ("bin/MSVCP140.dll", program(true, (14, 38), &[])),
            ],
        );
        let system = system("local", &[], &[], None);
        let found = requirements(&dir, &dir.join("bin/Game.exe"), &system);
        assert_eq!(found, Requirements::default());
    }

    #[test]
    fn an_older_visual_cpp_is_outdated() {
        let dir = game(
            "prerequisites-old",
            &[("Game.exe", program(false, (14, 38), &["msvcp140.dll"]))],
        );
        let exe = dir.join("Game.exe");
        let check = |name: &str, version| {
            let system = system(name, &[], &["msvcp140.dll"], version);
            requirements(&dir, &exe, &system).lacking
        };
        let old = check("old", Some((14, 29)));
        assert_eq!(
            lacking(&old),
            [(Prerequisite::VisualCppX86, Lack::Outdated)]
        );
        assert_eq!(old[0].installed.as_deref(), Some("14.29"));
        assert_eq!(old[0].required.as_deref(), Some("14.38"));
        assert_eq!(check("same", Some((14, 38))), []);
        assert_eq!(check("newer", Some((14, 50))), []);
        // the libraries are there: no conclusion without their version
        assert_eq!(check("unknown", None), []);
    }

    #[test]
    fn unreal_games_are_read_through_their_real_program() {
        let shipping = "Demo/Binaries/Win64/Demo-Win64-Shipping.exe";
        let dir = game(
            "prerequisites-unreal",
            &[
                ("Demo.exe", program(true, (14, 38), &["kernel32.dll"])),
                (
                    shipping,
                    program(true, (14, 38), &["vcruntime140_1.dll", "XINPUT1_3.dll"]),
                ),
                ("Demo/Content/Paks/Demo.pak", vec![1]),
                (
                    "Engine/Binaries/Win64/CrashReportClient.exe",
                    program(true, (14, 38), &["other.dll"]),
                ),
            ],
        );
        let system = system("unreal", &["kernel32.dll"], &[], None);
        let found = requirements(&dir, &dir.join("Demo.exe"), &system);
        assert_eq!(
            lacking(&found.lacking),
            [
                (Prerequisite::VisualCppX64, Lack::Missing),
                (Prerequisite::DirectX, Lack::Missing)
            ]
        );
        assert_eq!(found.unknown, Vec::<String>::new());
    }

    #[test]
    fn other_missing_libraries_are_named() {
        let dir = game(
            "prerequisites-unknown",
            &[(
                "Game.exe",
                program(
                    true,
                    (14, 0),
                    &[
                        "steam_api64.dll",
                        "api-ms-win-crt-runtime-l1-1-0.dll",
                        "msvcr90.dll",
                        "mfc90u.dll",
                        "user32.dll",
                    ],
                ),
            )],
        );
        let system = system("unknown", &["user32.dll"], &[], None);
        let found = requirements(&dir, &dir.join("Game.exe"), &system);
        assert_eq!(found.unknown, ["steam_api64.dll"]);
        assert_eq!(found.lacking, []);
    }

    #[test]
    fn exit_codes_of_the_installers() {
        assert_eq!(Installer::outcome(0), Some(Installed::Done));
        assert_eq!(Installer::outcome(1638), Some(Installed::Done));
        assert_eq!(Installer::outcome(3010), Some(Installed::RestartNeeded));
        assert_eq!(Installer::outcome(1602), None);
    }

    #[test]
    fn installed_components() {
        let system = system(
            "installed",
            &[
                "vcruntime140.dll",
                "d3dx9_43.dll",
                "xinput1_3.dll",
                "x3daudio1_7.dll",
            ],
            &["d3dx9_43.dll", "xinput1_3.dll"],
            None,
        );
        assert!(system.has_prerequisite(Prerequisite::VisualCppX64));
        assert!(!system.has_prerequisite(Prerequisite::VisualCppX86));
        assert!(!system.has_prerequisite(Prerequisite::DirectX));
    }

    #[test]
    fn anti_cheat_programs_are_found_by_their_folder() {
        let dir = tree(
            "anti-cheat",
            &[("Game/EasyAntiCheat/EasyAntiCheat_EOS_Setup.exe", 1)],
        );
        assert_eq!(anti_cheat(&dir), Some(AntiCheat::EasyAntiCheat));
        let dir = tree("anti-cheat-be", &[("BattlEye/BEService_x64.exe", 1)]);
        assert_eq!(anti_cheat(&dir), Some(AntiCheat::BattlEye));
        let dir = tree(
            "anti-cheat-none",
            &[("Game.exe", 1), ("EasyAntiCheat.txt", 1)],
        );
        assert_eq!(anti_cheat(&dir), None);
    }

    #[test]
    fn requirements_are_read_back() {
        let dir = game(
            "prerequisites-json",
            &[("Game.exe", program(true, (14, 38), &["msvcp140.dll"]))],
        );
        let found = requirements(&dir, &dir.join("Game.exe"), &system("json", &[], &[], None));
        let text = serde_json::to_string(&found).unwrap();
        assert!(
            text.contains(r#""prerequisite":"visual_cpp_x64","reason":"missing""#),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<Requirements>(&text).unwrap(), found);
    }
}
