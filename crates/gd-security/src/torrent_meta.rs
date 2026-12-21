//! Reading `.torrent` files (without downloading anything).

use std::path::{Component, Path};

use lava_torrent::bencode::BencodeElem;
use lava_torrent::torrent::v1::{Dictionary, File, Torrent};

use crate::file_rules::FileEntry;

/// Information read from a `.torrent` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentMeta {
    /// Hexadecimal SHA-1 info hash (lower case).
    pub info_hash: String,
    pub name: String,
    /// Files in torrent order, paths prefixed by the torrent name for multi-file torrents.
    pub files: Vec<FileEntry>,
    pub total_size: i64,
}

/// Text of a `….utf-8` key, which some torrents give next to a name written in another
/// encoding.
fn utf8_text(element: &BencodeElem) -> Option<String> {
    match element {
        BencodeElem::String(text) => Some(text.clone()),
        BencodeElem::Bytes(bytes) => String::from_utf8(bytes.clone()).ok(),
        _ => None,
    }
    .filter(|text| !text.is_empty())
}

/// Path of a file of a multi-file torrent, with `/` separators.
fn file_path(file: &File) -> String {
    let utf8 = file
        .extra_fields
        .as_ref()
        .and_then(|fields| fields.get("path.utf-8"))
        .and_then(|element| match element {
            BencodeElem::List(parts) => parts.iter().map(utf8_text).collect::<Option<Vec<_>>>(),
            _ => None,
        })
        // the same rule as the parser applies to `path`: no way out of the torrent folder
        .filter(|parts| {
            !parts.is_empty()
                && parts
                    .iter()
                    .all(|part| !matches!(part.as_str(), "." | ".."))
        });
    let parts = utf8.unwrap_or_else(|| parts_of(&file.path));
    parts.join("/")
}

/// The segments of a path as the torrent gave them. Windows reads a name such as `d:e.txt`
/// as a drive followed by a file: the two are put back together.
fn parts_of(path: &Path) -> Vec<String> {
    let mut drive = String::new();
    let mut parts = Vec::new();
    for component in path.components() {
        let text = component.as_os_str().to_string_lossy();
        match component {
            Component::Prefix(_) => drive = text.into_owned(),
            Component::RootDir => {}
            _ => parts.push(std::mem::take(&mut drive) + &text),
        }
    }
    if !drive.is_empty() {
        parts.push(drive);
    }
    parts
}

fn name_of(name: &str, info: Option<&Dictionary>) -> String {
    info.and_then(|fields| fields.get("name.utf-8"))
        .and_then(utf8_text)
        .unwrap_or_else(|| name.to_owned())
}

/// Maximum size accepted for a `.torrent` file.
pub const MAX_TORRENT_BYTES: usize = 10 * 1024 * 1024;

/// Parses a `.torrent` file. Fails when the content is not a valid torrent (for example an
/// HTML error page returned by an indexer).
pub fn parse_torrent(bytes: &[u8]) -> Result<TorrentMeta, String> {
    if bytes.len() > MAX_TORRENT_BYTES {
        return Err("the torrent file is too large".into());
    }
    let torrent = Torrent::read_from_bytes(bytes).map_err(|e| e.to_string())?;
    let name = name_of(&torrent.name, torrent.extra_info_fields.as_ref());
    let files = match &torrent.files {
        Some(files) => files
            .iter()
            .enumerate()
            .map(|(index, file)| FileEntry {
                index,
                path: format!("{name}/{}", file_path(file)),
                size: file.length,
            })
            .collect(),
        None => vec![FileEntry {
            index: 0,
            path: name.clone(),
            size: torrent.length,
        }],
    };
    Ok(TorrentMeta {
        info_hash: torrent.info_hash().to_ascii_lowercase(),
        name,
        total_size: torrent.length,
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal single-file torrent. The piece hash must not be valid UTF-8, otherwise the
    /// bencode reader decodes it as a string.
    fn single_file_torrent() -> Vec<u8> {
        let mut bytes =
            b"d4:infod6:lengthi5e4:name5:a.txt12:piece lengthi16384e6:pieces20:".to_vec();
        bytes.extend_from_slice(&[0xFFu8; 20]);
        bytes.extend_from_slice(b"ee");
        bytes
    }

    #[test]
    fn parses_single_file_torrents() {
        let meta = parse_torrent(&single_file_torrent()).unwrap();
        assert_eq!(meta.name, "a.txt");
        assert_eq!(meta.total_size, 5);
        assert_eq!(meta.files.len(), 1);
        assert_eq!(meta.files[0].path, "a.txt");
        assert_eq!(meta.info_hash.len(), 40);
    }

    #[test]
    fn parses_multi_file_torrents() {
        let mut bytes = b"d4:infod5:filesld6:lengthi3e4:pathl3:sub5:a.exeeed6:lengthi4e4:pathl5:b.txteee4:name4:Game12:piece lengthi16384e6:pieces20:".to_vec();
        bytes.extend_from_slice(&[0xFFu8; 20]);
        bytes.extend_from_slice(b"ee");
        let meta = parse_torrent(&bytes).unwrap();
        assert_eq!(meta.name, "Game");
        let paths: Vec<_> = meta.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["Game/sub/a.exe", "Game/b.txt"]);
        assert_eq!(meta.total_size, 7);
    }

    #[test]
    fn prefers_the_utf8_names() {
        let mut bytes = b"d4:infod5:filesld6:lengthi3e4:pathl5:a.txte10:path.utf-8l9:".to_vec();
        bytes.extend_from_slice("été.txt".as_bytes());
        bytes.extend_from_slice(b"eee4:name4:Game10:name.utf-86:");
        bytes.extend_from_slice("Été!".as_bytes());
        bytes.extend_from_slice(b"12:piece lengthi16384e6:pieces20:");
        bytes.extend_from_slice(&[0xFFu8; 20]);
        bytes.extend_from_slice(b"ee");
        let meta = parse_torrent(&bytes).unwrap();
        assert_eq!(meta.name, "Été!");
        assert_eq!(meta.files[0].path, "Été!/été.txt");
    }

    #[test]
    fn rejects_html_pages() {
        assert!(parse_torrent(b"<html><body>Please log in</body></html>").is_err());
    }
}
