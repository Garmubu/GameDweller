//! File names: safe ones for Windows, and the last part of a path.

/// Names Windows reserves for devices.
const RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Longest name kept, in bytes.
const MAX_NAME_BYTES: usize = 240;

/// Extensions of the files that run code: programs, libraries, drivers, scripts, shortcuts.
const PROGRAM_EXTENSIONS: [&str; 27] = [
    "exe", "dll", "com", "scr", "pif", "sys", "drv", "ocx", "cpl", "asi", "msi", "msp", "bat",
    "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "jar", "py", "lnk",
    "reg",
];

/// Whether a file name is the one of a program, a library or a script.
pub fn is_program_file(name: &str) -> bool {
    base_name(name).rsplit_once('.').is_some_and(|(_, ext)| {
        PROGRAM_EXTENSIONS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(ext))
    })
}

/// Last part of a path written with `/` or `\\`, ignoring final separators.
pub fn base_name(path: &str) -> &str {
    let path = path.trim_end_matches(['/', '\\']);
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Whether a file or folder name designates a device (`CON`, `nul.txt`).
pub fn is_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    RESERVED_NAMES
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(stem))
}

/// Makes one segment of a path received from outside a safe file or folder name: no
/// separator, no parent folder, no character or name that Windows refuses (`d:e.txt` would
/// write into a hidden stream of the file `d`). Refused characters become `_`.
pub fn clean_file_name(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\u{FFFD}' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let mut clean = trim_name(&replaced).to_owned();
    if clean.len() > MAX_NAME_BYTES {
        // the extension is kept: it tells what the file is
        let extension = clean
            .rfind('.')
            .map(|dot| clean.split_off(dot))
            .filter(|extension| extension.len() <= 16)
            .unwrap_or_default();
        let mut end = (MAX_NAME_BYTES - extension.len()).min(clean.len());
        while !clean.is_char_boundary(end) {
            end -= 1;
        }
        clean.truncate(end);
        clean = trim_name(&format!("{clean}{extension}")).to_owned();
    }
    if clean.is_empty() {
        "_".to_owned()
    } else if is_reserved_name(&clean) {
        format!("_{clean}")
    } else {
        clean
    }
}

/// Without surrounding spaces and final dots, which Windows drops (`..` becomes empty).
fn trim_name(name: &str) -> &str {
    name.trim().trim_end_matches(['.', ' '])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_part_of_a_path() {
        assert_eq!(base_name("D:\\Downloads\\Game\\"), "Game");
        assert_eq!(base_name("/data/Game"), "Game");
        assert_eq!(base_name("a\\b/c.exe"), "c.exe");
        assert_eq!(base_name("alone"), "alone");
        assert_eq!(base_name(""), "");
    }

    #[test]
    fn programs_are_known_by_their_extension() {
        for name in [
            "game.exe",
            "bin\\Steam_API64.DLL",
            "a/b/run.bat",
            "x.sav.ps1",
        ] {
            assert!(is_program_file(name), "{name}");
        }
        for name in [
            "slot1.sav",
            "exe",
            "game.exe.txt",
            "folder.dll/save.dat",
            "",
        ] {
            assert!(!is_program_file(name), "{name}");
        }
    }

    #[test]
    fn names_are_made_safe() {
        for (given, expected) in [
            ("d:e.txt", "d_e.txt"),
            ("CON", "_CON"),
            ("con.txt", "_con.txt"),
            ("Console.txt", "Console.txt"),
            ("..", "_"),
            (".", "_"),
            ("", "_"),
            ("a/b\\c", "a_b_c"),
            ("name. . ", "name"),
            ("Pokémon – Édition été", "Pokémon – Édition été"),
            (".hidden", ".hidden"),
        ] {
            assert_eq!(clean_file_name(given), expected, "{given}");
        }
        let long = format!("{}.exe", "é".repeat(300));
        let cleaned = clean_file_name(&long);
        assert!(cleaned.len() <= MAX_NAME_BYTES);
        assert!(cleaned.ends_with("é.exe"));
    }
}
