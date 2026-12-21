//! What the client knows of a torrent: its files under safe names, and its trackers.

use std::collections::HashSet;

use gd_common::files::clean_file_name;
use gd_security::torrent_meta::parse_torrent;
use librqbit::torrent_from_bytes;
use url::Url;

use crate::error::{TorrentError, TorrentResult};

/// A file of a torrent, in the order of the torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetainfoFile {
    /// Safe path relative to the download folder, with `/` separators: the folder of the
    /// torrent first when it holds several files.
    pub path: String,
    pub size: u64,
    /// Padding of a hybrid torrent: zeros, never written.
    pub padding: bool,
}

/// A torrent read from a `.torrent` file.
#[derive(Debug, Clone)]
pub struct Metainfo {
    /// Lower case hexadecimal info hash.
    pub info_hash: String,
    /// Safe name of the file or folder of the torrent.
    pub name: String,
    pub files: Vec<MetainfoFile>,
    pub private: bool,
    pub trackers: Vec<String>,
    /// The bencoded info dictionary, as received.
    info: Vec<u8>,
}

impl Metainfo {
    pub fn parse(bytes: &[u8]) -> TorrentResult<Self> {
        let invalid = |detail: String| TorrentError::InvalidTorrent(detail);
        // names as the security checks read them (UTF-8 names preferred)
        let names = parse_torrent(bytes).map_err(invalid)?;
        let torrent = torrent_from_bytes(bytes).map_err(|e| invalid(e.to_string()))?;
        let mut trackers: Vec<String> = Vec::new();
        for tracker in torrent.iter_announce() {
            let tracker = String::from_utf8_lossy(tracker.as_ref()).trim().to_owned();
            if !tracker.is_empty() && !trackers.contains(&tracker) {
                trackers.push(tracker);
            }
        }
        let raw_info = torrent.info.raw_bytes.as_ref().to_vec();
        let info = torrent
            .info
            .data
            .validate()
            .map_err(|e| invalid(format!("{e:#}")))?;
        let padding: Vec<bool> = info
            .iter_file_details()
            .map(|file| file.attrs().padding)
            .collect();
        if padding.len() != names.files.len() {
            return Err(invalid("inconsistent file list".into()));
        }
        let paths = safe_paths(names.files.iter().map(|file| file.path.as_str()));
        let files = names
            .files
            .iter()
            .zip(paths)
            .zip(padding)
            .map(|((file, path), padding)| MetainfoFile {
                path,
                size: u64::try_from(file.size).unwrap_or(0),
                padding,
            })
            .collect();
        Ok(Self {
            info_hash: names.info_hash,
            name: clean_file_name(&names.name),
            files,
            private: info.info().private,
            trackers,
            info: raw_info,
        })
    }

    /// Puts the files under another name than the one of the torrent (the folder of the
    /// files, or the file itself), so that they do not mix with files already there.
    pub fn set_root(&mut self, root: &str) {
        let root = clean_file_name(root);
        for file in &mut self.files {
            file.path = match file.path.split_once('/') {
                Some((_, rest)) => format!("{root}/{rest}"),
                None => root.clone(),
            };
        }
        self.name = root;
    }

    /// Bytes of the files that are not left out.
    pub fn wanted_size(&self, excluded: &[usize]) -> u64 {
        self.files
            .iter()
            .enumerate()
            .filter(|(index, file)| !file.padding && !excluded.contains(index))
            .map(|(_, file)| file.size)
            .sum()
    }

    /// The `.torrent` with only the trackers accepted by `keep`. The info dictionary, hence
    /// the info hash, does not change.
    pub(crate) fn with_trackers(&self, keep: impl Fn(&str) -> bool) -> Vec<u8> {
        fn text(out: &mut Vec<u8>, value: &str) {
            out.extend_from_slice(value.len().to_string().as_bytes());
            out.push(b':');
            out.extend_from_slice(value.as_bytes());
        }
        let trackers: Vec<&String> = self.trackers.iter().filter(|t| keep(t)).collect();
        let mut out = vec![b'd'];
        if let Some(first) = trackers.first() {
            text(&mut out, "announce");
            text(&mut out, first);
            text(&mut out, "announce-list");
            out.push(b'l');
            for tracker in &trackers {
                out.push(b'l');
                text(&mut out, tracker);
                out.push(b'e');
            }
            out.push(b'e');
        }
        text(&mut out, "info");
        out.extend_from_slice(&self.info);
        out.push(b'e');
        out
    }
}

/// Whether a tracker is reached over HTTP, the only trackers a SOCKS proxy covers.
pub(crate) fn is_http_tracker(tracker: &str) -> bool {
    Url::parse(tracker).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

/// Safe and distinct paths for the files of a torrent. Two files whose names become the same
/// (Windows ignores case) are numbered.
fn safe_paths<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut taken: HashSet<String> = HashSet::new();
    let mut folders: HashSet<String> = HashSet::new();
    paths
        .map(|path| {
            let mut segments: Vec<String> = path.split('/').map(clean_file_name).collect();
            let name = segments.pop().unwrap_or_default();
            let mut folder = String::new();
            for segment in segments {
                // a folder may not take the name of a file already listed
                let segment = numbered(&segment, |candidate| {
                    !taken.contains(&format!("{folder}{candidate}").to_lowercase())
                });
                folder.push_str(&segment);
                folders.insert(folder.to_lowercase());
                folder.push('/');
            }
            let name = numbered(&name, |candidate| {
                let path = format!("{folder}{candidate}").to_lowercase();
                !taken.contains(&path) && !folders.contains(&path)
            });
            let path = format!("{folder}{name}");
            taken.insert(path.to_lowercase());
            path
        })
        .collect()
}

/// The name, or `name (2)`, `name (3)`… until `free` accepts it. The extension stays last.
pub(crate) fn numbered(name: &str, free: impl Fn(&str) -> bool) -> String {
    if free(name) {
        return name.to_owned();
    }
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    let mut number = 2u32;
    loop {
        let candidate = format!("{stem} ({number}){extension}");
        if free(&candidate) {
            return candidate;
        }
        number += 1;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A `.torrent` of several files under `name`, with fake piece hashes.
    pub(crate) fn torrent(name: &str, files: &[&[&str]], trackers: &[&str]) -> Vec<u8> {
        fn text(out: &mut Vec<u8>, value: &str) {
            out.extend_from_slice(format!("{}:{value}", value.len()).as_bytes());
        }
        let mut out = b"d".to_vec();
        if !trackers.is_empty() {
            text(&mut out, "announce-list");
            out.push(b'l');
            for tracker in trackers {
                out.push(b'l');
                text(&mut out, tracker);
                out.push(b'e');
            }
            out.push(b'e');
        }
        out.extend_from_slice(b"4:infod5:filesl");
        for file in files {
            out.extend_from_slice(b"d6:lengthi3e4:pathl");
            for part in *file {
                text(&mut out, part);
            }
            out.extend_from_slice(b"ee");
        }
        out.extend_from_slice(b"e4:name");
        text(&mut out, name);
        out.extend_from_slice(b"12:piece lengthi16384e6:pieces20:");
        out.extend_from_slice(&[0xFF; 20]);
        out.extend_from_slice(b"ee");
        out
    }

    #[test]
    fn names_are_made_safe_and_distinct() {
        let meta = Metainfo::parse(&torrent(
            "Game: été",
            &[&["d:e.txt"], &["CON.txt"], &["a?"], &["A*"], &["sub", "x"]],
            &[],
        ))
        .unwrap();
        assert_eq!(meta.name, "Game_ été");
        let paths: Vec<_> = meta.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "Game_ été/d_e.txt",
                "Game_ été/_CON.txt",
                "Game_ été/a_",
                "Game_ été/A_ (2)",
                "Game_ été/sub/x"
            ]
        );
    }

    #[test]
    fn nothing_leaves_the_folder_of_the_torrent() {
        // a torrent naming a parent folder is refused or renamed, never followed
        match Metainfo::parse(&torrent("Game", &[&["..", "x"]], &[])) {
            Ok(meta) => assert_eq!(meta.files[0].path, "Game/_/x"),
            Err(TorrentError::InvalidTorrent(_)) => {}
            Err(other) => panic!("{other}"),
        }
    }

    #[test]
    fn trackers_are_filtered_without_changing_the_info_hash() {
        let meta = Metainfo::parse(&torrent(
            "Game",
            &[&["a"], &["b"]],
            &[
                "udp://tracker.example:80",
                "https://tracker.example/announce",
            ],
        ))
        .unwrap();
        assert_eq!(meta.trackers.len(), 2);
        let filtered = Metainfo::parse(&meta.with_trackers(is_http_tracker)).unwrap();
        assert_eq!(filtered.trackers, ["https://tracker.example/announce"]);
        assert_eq!(filtered.info_hash, meta.info_hash);
        let none = Metainfo::parse(&meta.with_trackers(|_| false)).unwrap();
        assert!(none.trackers.is_empty());
        assert_eq!(none.info_hash, meta.info_hash);
    }
}
