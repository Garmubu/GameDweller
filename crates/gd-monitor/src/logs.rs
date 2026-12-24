//! Logs written by the game in the box: the standard files of its engine, then any other log
//! file, read before the box is deleted. Only their
//! end is kept, with the lines that mention an error, and the Windows user name is hidden.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use gd_common::files::base_name;
use serde::Serialize;

use crate::boxfs::{self, PathMapping};
use crate::registry::glob_match;

/// Log files kept at most.
pub const MAX_FILES: usize = 5;
/// Lines kept from the end of a file.
pub const MAX_LINES: usize = 400;
/// Bytes kept from the end of a file.
pub const MAX_FILE_BYTES: usize = 64 * 1024;
/// Bytes kept for all the files.
pub const MAX_TOTAL_BYTES: usize = 256 * 1024;
/// Longest line kept, in characters.
pub const MAX_LINE_CHARS: usize = 1_000;
/// Lines that mention an error, kept at most per file.
const MAX_IMPORTANT: usize = 40;
/// Folders examined below the profile and the game folder.
const MAX_DEPTH: usize = 9;
/// Entries examined at most.
const MAX_ENTRIES: usize = 50_000;
/// Placeholder of the Windows user name in the paths.
pub const USER_PLACEHOLDER: &str = "%USERNAME%";

/// Words of the lines shown first.
const IMPORTANT_WORDS: [&str; 14] = [
    "exception",
    "error",
    "failed",
    "crash",
    "fatal",
    "assert",
    "nullreference",
    "could not",
    "unable to",
    "steamapi",
    "timeout",
    "socket",
    "d3d",
    "vulkan",
];

/// Words of a line about the network.
const NETWORK_WORDS: [&str; 10] = [
    "socket",
    "timeout",
    "timed out",
    "connect",
    "network",
    "http",
    "dns",
    "internet",
    "unreachable",
    "host",
];

/// A line that mentions an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    /// Line number in the file.
    pub number: u64,
    pub text: String,
}

/// End of a log file written by the game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogExtract {
    /// Path on the real machine, the user name hidden.
    pub path: String,
    /// Engine whose standard log it is (`unity`, `renpy`…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// The main log of the engine of the game.
    pub main: bool,
    /// Lines of the file before the kept end.
    pub skipped_lines: u64,
    pub text: String,
    pub important: Vec<LogLine>,
}

impl LogExtract {
    /// Whether a line of the file speaks of the network.
    pub fn mentions_network(&self) -> bool {
        self.important.iter().any(|line| {
            let lower = line.text.to_lowercase();
            NETWORK_WORDS.iter().any(|word| lower.contains(word))
        })
    }
}

/// Standard log files of the engines, relative to the user profile or to the game folder:
/// (engine, pattern, main log). The first ones of an engine are shown first.
const ENGINE_LOGS: [(&str, &str, bool); 24] = [
    ("unity", r"appdata\locallow\*\player.log", true),
    ("unity", r"appdata\locallow\*\player-prev.log", false),
    ("unity", r"appdata\local\temp\*\crashes\*\error.log", false),
    ("unreal", r"appdata\local\*\saved\logs\*.log", true),
    ("unreal", r"*saved\logs\*.log", true),
    ("unreal", r"*saved\crashes\*\*.log", false),
    (
        "godot",
        r"appdata\roaming\godot\app_userdata\*\logs\*.log",
        true,
    ),
    ("godot", r"appdata\roaming\*\logs\*.log", true),
    ("gamemaker", r"appdata\local\*.log", true),
    ("gamemaker", r"appdata\local\*\*.log", true),
    // written by Chromium beside the program
    ("rpgmaker_mv", "debug.log", true),
    ("nwjs", "debug.log", true),
    ("electron", r"appdata\roaming\*\logs\*.log", true),
    ("electron", "debug.log", false),
    // the error that stopped the game, then its other logs
    ("renpy", "traceback.txt", true),
    ("renpy", "errors.txt", true),
    ("renpy", "log.txt", true),
    ("renpy", r"appdata\roaming\renpy\*\traceback.txt", true),
    ("java", r"*hs_err_pid*.log", true),
    ("java", r"*logs\latest.log", true),
    ("dosbox", r"*stderr.txt", true),
    ("dosbox", r"*stdout.txt", false),
    ("scummvm", r"appdata\roaming\scummvm\logs\scummvm.log", true),
    ("scummvm", r"*scummvm.log", true),
];

/// Words in the name of a text file written by a program that failed.
const LOG_WORDS: [&str; 5] = ["log", "crash", "error", "output", "traceback"];

/// Folders of Windows whose logs are not the game's.
const NOT_GAME: [&str; 5] = [
    r"appdata\local\microsoft\*",
    r"appdata\roaming\microsoft\*",
    r"appdata\local\packages\*",
    r"appdata\local\temp\*\*.tmp*",
    r"appdata\locallow\microsoft\*",
];

/// Where the logs are looked for.
#[derive(Debug, Clone)]
pub struct LogSearch<'a> {
    pub box_folder: &'a Path,
    pub mapping: &'a PathMapping,
    /// Game folder (real path).
    pub game_folder: Option<&'a str>,
    /// Engine of the game, when recognised.
    pub engine: Option<&'a str>,
}

#[derive(Debug)]
struct Candidate {
    /// Order: main log of the game engine, its other logs, other engines, other files; then
    /// the order of [`ENGINE_LOGS`].
    rank: (u8, usize),
    engine: Option<&'static str>,
    main: bool,
    box_path: PathBuf,
    real: String,
}

/// Files under `root`, with their path relative to it (lower case, `\` separators).
fn files_under(root: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut entries_seen = 0;
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            entries_seen += 1;
            if entries_seen > MAX_ENTRIES {
                return found;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() && depth < MAX_DEPTH {
                stack.push((path, depth + 1));
            } else if kind.is_file()
                && let Ok(relative) = path.strip_prefix(root)
            {
                let relative = relative.to_string_lossy().replace('/', "\\").to_lowercase();
                found.push((path, relative));
            }
        }
    }
    found
}

/// Whether a file name looks like a log (`.log`, or `.txt` named after a log or a crash).
fn generic_log(relative: &str) -> bool {
    let name = base_name(relative);
    name.ends_with(".log")
        || (name.ends_with(".txt") && LOG_WORDS.iter().any(|word| name.contains(word)))
}

/// Log files of the box, best first.
fn candidates(search: &LogSearch) -> Vec<Candidate> {
    let mut roots: Vec<(PathBuf, bool)> =
        vec![(search.box_folder.join("user").join("current"), true)];
    if let Some(relative) = search
        .game_folder
        .and_then(|folder| boxfs::box_relative(folder, search.mapping))
    {
        let folder = relative
            .split('\\')
            .fold(search.box_folder.to_path_buf(), |path, part| {
                path.join(part)
            });
        roots.push((folder, false));
    }
    let mut list = Vec::new();
    for (root, profile) in roots {
        for (box_path, relative) in files_under(&root) {
            if profile
                && NOT_GAME
                    .iter()
                    .any(|pattern| glob_match(pattern, &relative))
            {
                continue;
            }
            let matching = |(_, (_, pattern, _)): &(usize, &(&str, &str, bool))| {
                glob_match(pattern, &relative)
            };
            let known = || ENGINE_LOGS.iter().enumerate().filter(matching);
            // Only the logs of the engine of the game are named after it: several engines
            // write the same files.
            let own = known().find(|(_, (engine, _, _))| Some(*engine) == search.engine);
            let (rank, engine, main) = match own {
                Some((order, (engine, _, main))) => {
                    ((u8::from(!*main), order), Some(*engine), *main)
                }
                None if known().next().is_some() => ((2, 0), None, false),
                None if generic_log(&relative) => ((3, 0), None, false),
                None => continue,
            };
            let Some(real) = box_path
                .strip_prefix(search.box_folder)
                .ok()
                .and_then(|path| boxfs::host_path(&path.to_string_lossy(), search.mapping))
            else {
                continue;
            };
            list.push(Candidate {
                rank,
                engine,
                main,
                box_path,
                real,
            });
        }
    }
    list.sort_by(|a, b| (a.rank, &a.real).cmp(&(b.rank, &b.real)));
    // A single main log.
    let mut main_seen = false;
    for candidate in &mut list {
        if candidate.main && std::mem::replace(&mut main_seen, true) {
            candidate.main = false;
        }
    }
    list
}

/// Text of a log, whatever its encoding (UTF-16 with a byte order mark, else UTF-8).
fn decode(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Hides the Windows user name in the paths of a text (`C:\Users\Alice\…`).
pub fn hide_user(text: &str, user: Option<&str>) -> String {
    let Some(user) = user.filter(|user| !user.is_empty()) else {
        return text.to_owned();
    };
    let mut result = text.to_owned();
    for separator in ['\\', '/'] {
        let needle = format!("users{separator}{}", user.to_lowercase());
        loop {
            let lower = result.to_lowercase();
            let Some(start) = lower.find(&needle) else {
                break;
            };
            let name_start = start + "users".len() + 1;
            let name_end = name_start + user.len();
            let boundary = lower[name_end..]
                .chars()
                .next()
                .is_none_or(|next| !next.is_alphanumeric() && next != '_' && next != '.');
            if !boundary
                || !result.is_char_boundary(name_start)
                || !result.is_char_boundary(name_end)
            {
                break;
            }
            result.replace_range(name_start..name_end, USER_PLACEHOLDER);
        }
    }
    result
}

/// Cuts a line to [`MAX_LINE_CHARS`] characters.
fn cut(line: &str) -> String {
    match line.char_indices().nth(MAX_LINE_CHARS) {
        Some((index, _)) => format!("{}…", &line[..index]),
        None => line.to_owned(),
    }
}

/// End of a file: its last [`MAX_LINES`] lines within `budget` bytes, with the number of
/// lines before them.
fn read_end(path: &Path, budget: usize, user: Option<&str>) -> Option<(String, u64, Vec<LogLine>)> {
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let keep = budget.min(MAX_FILE_BYTES) as u64;
    let start = size.saturating_sub(keep);
    // Lines before the kept end, counted without reading them all at once.
    let mut skipped_lines = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    let mut remaining = start;
    while remaining > 0 {
        let chunk = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..chunk]).ok()?;
        skipped_lines += buffer[..chunk]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count() as u64;
        remaining -= chunk as u64;
    }
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    let text = decode(&tail);
    let mut lines: Vec<&str> = text.lines().collect();
    // A partial first line is dropped when the file was cut.
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
        skipped_lines += 1;
    }
    if lines.len() > MAX_LINES {
        skipped_lines += (lines.len() - MAX_LINES) as u64;
        lines.drain(..lines.len() - MAX_LINES);
    }
    let lines: Vec<String> = lines
        .iter()
        .map(|line| hide_user(&cut(line), user))
        .collect();
    let important = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            let lower = line.to_lowercase();
            IMPORTANT_WORDS.iter().any(|word| lower.contains(word))
        })
        .take(MAX_IMPORTANT)
        .map(|(index, line)| LogLine {
            number: skipped_lines + index as u64 + 1,
            text: line.clone(),
        })
        .collect();
    Some((lines.join("\n"), skipped_lines, important))
}

/// The logs written by the game, best first, within the limits.
pub fn collect(search: &LogSearch) -> Vec<LogExtract> {
    let user = search.mapping.user_profile.as_deref().map(base_name);
    let mut extracts = Vec::new();
    let mut total = 0usize;
    for candidate in candidates(search) {
        if extracts.len() >= MAX_FILES || total >= MAX_TOTAL_BYTES {
            break;
        }
        let Some((text, skipped_lines, important)) =
            read_end(&candidate.box_path, MAX_TOTAL_BYTES - total, user)
        else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        total += text.len();
        extracts.push(LogExtract {
            path: hide_user(&candidate.real, user),
            engine: candidate.engine.map(str::to_owned),
            main: candidate.main,
            skipped_lines,
            text,
            important,
        });
    }
    extracts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapping() -> PathMapping {
        PathMapping {
            user_profile: Some(r"C:\Users\Alice".into()),
            all_users: Some(r"C:\ProgramData".into()),
        }
    }

    fn write(path: PathBuf, content: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn engine_logs_come_first_within_the_limits() {
        let root = std::env::temp_dir().join(format!("gd-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let profile = root.join("user").join("current").join("AppData");
        let mut unity = b"Initialize engine version\r\n".to_vec();
        for index in 0..600 {
            unity.extend(format!("frame {index}\r\n").bytes());
        }
        unity.extend(
            b"NullReferenceException: Object reference not set\r\n  at Loader.Start () in C:\\Users\\Alice\\Game\\Loader.cs\r\n",
        );
        write(
            profile.join(r"LocalLow\Studio\Signalis\Player.log".replace('\\', "/")),
            &unity,
        );
        write(
            profile.join("Local/Signalis/Saved/Logs/Signalis.log"),
            b"LogInit: Error: Failed to connect: socket timeout\n",
        );
        write(
            profile.join("Local/Microsoft/CLR_v4.0/UsageLogs/game.exe.log"),
            b"clr\n",
        );
        write(
            root.join("drive/D/Jeux/Signalis/crash_output.txt"),
            &[vec![b'x'; 2_000], b"\nfatal\n".to_vec()].concat(),
        );
        write(
            root.join("drive/D/Jeux/Signalis/readme.txt"),
            b"not a log\n",
        );
        let search = LogSearch {
            box_folder: &root,
            mapping: &mapping(),
            game_folder: Some(r"\\?\D:\Jeux\Signalis"),
            engine: Some("unity"),
        };
        let logs = collect(&search);
        let paths: Vec<&str> = logs.iter().map(|log| log.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                r"C:\Users\%USERNAME%\AppData\LocalLow\Studio\Signalis\Player.log",
                r"C:\Users\%USERNAME%\AppData\Local\Signalis\Saved\Logs\Signalis.log",
                r"D:\Jeux\Signalis\crash_output.txt",
            ]
        );
        let player = &logs[0];
        assert!(player.main && player.engine.as_deref() == Some("unity"));
        assert_eq!(player.text.lines().count(), MAX_LINES);
        assert_eq!(player.skipped_lines, 603 - MAX_LINES as u64);
        assert_eq!(player.important.len(), 1);
        assert_eq!(player.important[0].number, 602);
        assert!(player.text.contains(r"C:\Users\%USERNAME%\Game\Loader.cs"));
        assert!(!player.mentions_network());
        assert!(!logs[1].main);
        assert!(logs[1].mentions_network());
        // Long lines are cut.
        let long = logs[2].text.lines().next().unwrap();
        assert_eq!(long.chars().count(), MAX_LINE_CHARS + 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn each_engine_has_its_own_logs() {
        let root = std::env::temp_dir().join(format!("gd-logs-engines-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let game = root.join("drive/D/Jeux/Lost Isle");
        for name in [
            "errors.txt",
            "log.txt",
            "traceback.txt",
            "readme.txt",
            "hs_err_pid42.log",
            "debug.log",
        ] {
            write(game.join(name), name.as_bytes());
        }
        let main_log = "user/current/AppData/Roaming/Lost Isle/logs/main.log";
        write(root.join(main_log), b"main");
        let logs = |engine| {
            let search = LogSearch {
                box_folder: &root,
                mapping: &mapping(),
                game_folder: Some(r"D:\Jeux\Lost Isle"),
                engine,
            };
            collect(&search)
                .into_iter()
                .map(|log| (base_name(&log.path).to_owned(), log.main))
                .collect::<Vec<_>>()
        };
        let first = |engine| logs(Some(engine)).remove(0);
        assert_eq!(first("renpy"), ("traceback.txt".to_owned(), true));
        assert_eq!(logs(Some("renpy"))[1], ("errors.txt".to_owned(), false));
        assert_eq!(first("rpgmaker_mv"), ("debug.log".to_owned(), true));
        assert_eq!(first("electron"), ("main.log".to_owned(), true));
        assert_eq!(first("java"), ("hs_err_pid42.log".to_owned(), true));
        // without a known engine, no file is the main log
        assert!(
            logs(None)
                .iter()
                .all(|(name, main)| !main && name != "readme.txt")
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn encodings_and_user_names() {
        let utf16: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("é log".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        assert_eq!(decode(&utf16), "é log");
        assert_eq!(decode(b"\xEF\xBB\xBFplain"), "plain");
        assert_eq!(
            hide_user(r"c:\users\alice\x and C:/Users/Alice/y", Some("Alice")),
            r"c:\users\%USERNAME%\x and C:/Users/%USERNAME%/y"
        );
        assert_eq!(
            hide_user(r"C:\Users\Alice2\x", Some("Alice")),
            r"C:\Users\Alice2\x"
        );
        assert_eq!(hide_user("text", None), "text");
        assert!(generic_log(r"logs\output_log.txt"));
        assert!(!generic_log(r"readme.txt"));
    }
}
