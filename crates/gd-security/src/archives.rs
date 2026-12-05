//! Archive inspection: detects password-protected archives without extracting them.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde::Serialize;

/// Kind of archive, from its signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveKind {
    Zip,
    SevenZip,
    Rar,
}

impl ArchiveKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ArchiveKind::Zip => "zip",
            ArchiveKind::SevenZip => "7z",
            ArchiveKind::Rar => "rar",
        }
    }
}

/// Detects an archive from its first bytes.
pub fn sniff_archive(header: &[u8]) -> Option<ArchiveKind> {
    if header.starts_with(b"PK\x03\x04") || header.starts_with(b"PK\x05\x06") {
        Some(ArchiveKind::Zip)
    } else if header.starts_with(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]) {
        Some(ArchiveKind::SevenZip)
    } else if header.starts_with(b"Rar!\x1A\x07") {
        Some(ArchiveKind::Rar)
    } else {
        None
    }
}

/// Reads the first bytes of a file.
pub fn read_header(path: &Path, length: usize) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0u8; length];
    let mut read = 0;
    while read < length {
        let count = file.read(&mut buffer[read..])?;
        if count == 0 {
            break;
        }
        read += count;
    }
    buffer.truncate(read);
    file.seek(SeekFrom::Start(0))?;
    Ok(buffer)
}

/// Whether the archive is protected by a password. `Err` when the archive cannot be read.
pub fn is_encrypted(path: &Path, kind: ArchiveKind) -> Result<bool, String> {
    match kind {
        ArchiveKind::Zip => zip_encrypted(path),
        ArchiveKind::SevenZip => seven_zip_encrypted(path),
        ArchiveKind::Rar => rar_encrypted(path),
    }
}

fn zip_encrypted(path: &Path) -> Result<bool, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(|e| e.to_string())?;
        if entry.encrypted() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn seven_zip_encrypted(path: &Path) -> Result<bool, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    match sevenz_rust2::ArchiveReader::new(file, sevenz_rust2::Password::empty()) {
        Ok(reader) => {
            let archive = reader.archive();
            Ok((0..archive.files.len()).any(|index| archive.is_file_encrypted(index)))
        }
        // Encrypted headers: the file list itself needs the password.
        Err(sevenz_rust2::Error::PasswordRequired) => Ok(true),
        Err(error) => Err(error.to_string()),
    }
}

fn rar_encrypted(path: &Path) -> Result<bool, String> {
    let archive = unrar::Archive::new(path);
    let mut open = match archive.open_for_listing() {
        Ok(open) => open,
        Err(error) if error.code == unrar::error::Code::MissingPassword => return Ok(true),
        Err(error) => return Err(error.to_string()),
    };
    if open.has_encrypted_headers() {
        return Ok(true);
    }
    loop {
        match open.read_header() {
            Ok(Some(entry)) => {
                if entry.entry().is_encrypted() {
                    return Ok(true);
                }
                open = entry.skip().map_err(|e| e.to_string())?;
            }
            Ok(None) => return Ok(false),
            Err(error) if error.code == unrar::error::Code::MissingPassword => return Ok(true),
            Err(error) => return Err(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_signatures() {
        assert_eq!(sniff_archive(b"PK\x03\x04rest"), Some(ArchiveKind::Zip));
        assert_eq!(
            sniff_archive(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, 0, 4]),
            Some(ArchiveKind::SevenZip)
        );
        assert_eq!(
            sniff_archive(b"Rar!\x1A\x07\x01\x00"),
            Some(ArchiveKind::Rar)
        );
        assert_eq!(sniff_archive(b"MZ\x90\x00"), None);
        assert_eq!(ArchiveKind::SevenZip.as_str(), "7z");
    }

    #[test]
    fn zip_without_password() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("gd-zip-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plain.zip");
        {
            let file = File::create(&path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("readme.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"hello").unwrap();
            writer.finish().unwrap();
        }
        let header = read_header(&path, 8).unwrap();
        assert_eq!(sniff_archive(&header), Some(ArchiveKind::Zip));
        assert_eq!(is_encrypted(&path, ArchiveKind::Zip), Ok(false));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corrupted_archives_are_errors() {
        let dir = std::env::temp_dir().join(format!("gd-bad-archive-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.7z");
        std::fs::write(&path, [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, 0, 4, 1, 2, 3]).unwrap();
        assert!(is_encrypted(&path, ArchiveKind::SevenZip).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
