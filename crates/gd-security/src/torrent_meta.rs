//! Reading `.torrent` files (without downloading anything).

use lava_torrent::torrent::v1::Torrent;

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

/// Maximum size accepted for a `.torrent` file.
pub const MAX_TORRENT_BYTES: usize = 10 * 1024 * 1024;

/// Parses a `.torrent` file. Fails when the content is not a valid torrent (for example an
/// HTML error page returned by an indexer).
pub fn parse_torrent(bytes: &[u8]) -> Result<TorrentMeta, String> {
    if bytes.len() > MAX_TORRENT_BYTES {
        return Err("the torrent file is too large".into());
    }
    let torrent = Torrent::read_from_bytes(bytes).map_err(|e| e.to_string())?;
    let files = match &torrent.files {
        Some(files) => files
            .iter()
            .enumerate()
            .map(|(index, file)| {
                let relative = file
                    .path
                    .components()
                    .map(|component| component.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                FileEntry {
                    index,
                    path: format!("{}/{relative}", torrent.name),
                    size: file.length,
                }
            })
            .collect(),
        None => vec![FileEntry {
            index: 0,
            path: torrent.name.clone(),
            size: torrent.length,
        }],
    };
    Ok(TorrentMeta {
        info_hash: torrent.info_hash().to_ascii_lowercase(),
        name: torrent.name.clone(),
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
    fn rejects_html_pages() {
        assert!(parse_torrent(b"<html><body>Please log in</body></html>").is_err());
    }
}
