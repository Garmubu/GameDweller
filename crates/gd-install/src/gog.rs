//! Games installed by a GOG installer.

use std::fs;
use std::path::Path;

/// Version of the GOG game installed in `folder`. The `goggame-<id>.info` files of the
/// folder name the game but not its version (their `version` is the one of the file
/// format): it is the one that the GOG installer writes in the registry.
pub fn installed_version(folder: &Path) -> Option<String> {
    game_ids(folder)
        .iter()
        .find_map(|id| registered_version(id, folder))
        .and_then(|text| clean_version(&text))
}

/// Identifiers of the `goggame-<id>.info` files: the game, and its DLC.
fn game_ids(folder: &Path) -> Vec<String> {
    let mut ids: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let id = name.strip_prefix("goggame-")?.strip_suffix(".info")?;
            id.bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| id.to_owned())
        })
        .collect();
    ids.sort();
    ids
}

/// `1.5.78.11833` out of `v1.5.78.11833 (64bit)`.
fn clean_version(text: &str) -> Option<String> {
    let first = text.split_whitespace().next()?;
    let version = first.trim_start_matches(['v', 'V']);
    version
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| version.to_owned())
}

/// Version written in the registry for a game whose folder is `folder` (a copy of the game
/// made elsewhere may have another version).
#[cfg(windows)]
fn registered_version(id: &str, folder: &Path) -> Option<String> {
    let key = windows_registry::LOCAL_MACHINE
        .options()
        .read()
        .access(crate::uninstall::VIEW_32)
        .open(format!(r"SOFTWARE\GOG.com\Games\{id}"))
        .ok()?;
    let path = key.get_string("path").ok()?;
    crate::uninstall::same_folder(&path, &folder.display().to_string())
        .then(|| key.get_string("ver").ok())
        .flatten()
}

#[cfg(not(windows))]
fn registered_version(_id: &str, _folder: &Path) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_come_from_the_file_names() {
        let dir = std::env::temp_dir().join(format!("gd-gog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for name in [
            "goggame-1207658924.info",
            "goggame-1207658924.hashdb",
            "goggame-x.info",
            "game.exe",
        ] {
            fs::write(dir.join(name), b"{}").unwrap();
        }
        assert_eq!(game_ids(&dir), ["1207658924"]);
        assert_eq!(installed_version(&dir), None);
        fs::remove_dir_all(&dir).unwrap();
        assert!(game_ids(&dir).is_empty());
    }

    #[test]
    fn versions_lose_their_comments() {
        assert_eq!(
            clean_version("v1.5.78.11833 (64bit)").as_deref(),
            Some("1.5.78.11833")
        );
        assert_eq!(clean_version("4.04").as_deref(), Some("4.04"));
        assert_eq!(clean_version("final cut"), None);
        assert_eq!(clean_version(""), None);
    }
}
