//! Archive extraction (ZIP, 7z, RAR, split volumes) with our own libraries.

use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::detect::InstallerKind;
use crate::error::{InstallError, Result};
use crate::fsops::safe_join;
use crate::progress::{ByteProgress, Observer, Phase};

/// Volumes of a split archive (`game.7z.001`, `game.7z.002`…), or the file itself.
pub fn split_volumes(first: &Path) -> Vec<PathBuf> {
    let Some(name) = first
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
    else {
        return vec![first.to_path_buf()];
    };
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return vec![first.to_path_buf()];
    };
    let numeric = extension.len() == 3 && extension.chars().all(|c| c.is_ascii_digit());
    if !numeric || extension != "001" {
        return vec![first.to_path_buf()];
    }
    let mut volumes = vec![first.to_path_buf()];
    for index in 2..1000 {
        let candidate = first.with_file_name(format!("{stem}.{index:03}"));
        if !candidate.is_file() {
            break;
        }
        volumes.push(candidate);
    }
    volumes
}

/// Reads several files as one continuous stream.
pub struct MultiFile {
    parts: Vec<(File, u64, u64)>,
    position: u64,
    length: u64,
}

impl MultiFile {
    pub fn open(paths: &[PathBuf]) -> Result<Self> {
        let mut parts = Vec::with_capacity(paths.len());
        let mut start = 0u64;
        for path in paths {
            let file = File::open(path).map_err(|error| InstallError::io(path, error))?;
            let length = file
                .metadata()
                .map_err(|error| InstallError::io(path, error))?
                .len();
            parts.push((file, start, length));
            start += length;
        }
        Ok(MultiFile {
            parts,
            position: 0,
            length: start,
        })
    }

    pub fn len(&self) -> u64 {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }
}

impl Read for MultiFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() || self.position >= self.length {
            return Ok(0);
        }
        let position = self.position;
        let Some((file, start, length)) = self
            .parts
            .iter_mut()
            .find(|(_, start, length)| position >= *start && position < *start + *length)
        else {
            return Ok(0);
        };
        let offset = position - *start;
        let available = (*length - offset).min(buffer.len() as u64) as usize;
        file.seek(SeekFrom::Start(offset))?;
        let read = file.read(&mut buffer[..available])?;
        self.position += read as u64;
        Ok(read)
    }
}

impl Seek for MultiFile {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        let position = match target {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.length.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        };
        let Some(position) = position else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start of the archive",
            ));
        };
        self.position = position;
        Ok(position)
    }
}

fn write_stream(
    reader: &mut dyn Read,
    target: &Path,
    progress: &mut ByteProgress<'_>,
) -> Result<()> {
    crate::fsops::write_stream(reader, target, progress, |error| InstallError::Archive {
        path: target.to_path_buf(),
        message: error.to_string(),
    })
}

fn check_space(destination: &Path, needed: u64) -> Result<()> {
    if let Some(available) = crate::platform::free_space(destination)
        && needed > available
    {
        return Err(InstallError::NotEnoughSpace { needed, available });
    }
    Ok(())
}

/// Extracts an archive into `destination` (created if needed), with the `password` of a
/// protected archive.
pub fn extract(
    kind: InstallerKind,
    archive: &Path,
    destination: &Path,
    observer: &dyn Observer,
    password: Option<&str>,
) -> Result<()> {
    fs::create_dir_all(destination).map_err(|error| InstallError::io(destination, error))?;
    match kind {
        InstallerKind::Zip => extract_zip(archive, destination, observer, password),
        InstallerKind::SevenZip => extract_7z(archive, destination, observer, password),
        InstallerKind::Rar => extract_rar(archive, destination, observer, password),
        _ => Err(InstallError::Archive {
            path: archive.to_path_buf(),
            message: format!("{} is not an archive", kind.as_str()),
        }),
    }
}

/// Error of a protected archive: missing password, or wrong one.
fn password_error(path: &Path, password: Option<&str>) -> InstallError {
    match password {
        Some(_) => InstallError::WrongPassword(path.to_path_buf()),
        None => InstallError::PasswordProtected(path.to_path_buf()),
    }
}

fn zip_error(path: &Path, error: zip::result::ZipError, password: Option<&str>) -> InstallError {
    match error {
        zip::result::ZipError::UnsupportedArchive(zip::result::ZipError::PASSWORD_REQUIRED)
        | zip::result::ZipError::InvalidPassword => password_error(path, password),
        other => InstallError::Archive {
            path: path.to_path_buf(),
            message: other.to_string(),
        },
    }
}

fn extract_zip(
    path: &Path,
    destination: &Path,
    observer: &dyn Observer,
    password: Option<&str>,
) -> Result<()> {
    let reader = MultiFile::open(&split_volumes(path))?;
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|error| zip_error(path, error, password))?;
    let mut total = 0u64;
    let mut encrypted = vec![false; archive.len()];
    for (index, flag) in encrypted.iter_mut().enumerate() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|error| zip_error(path, error, password))?;
        if entry.encrypted() && password.is_none() {
            return Err(InstallError::PasswordProtected(path.to_path_buf()));
        }
        *flag = entry.encrypted();
        total = total.saturating_add(entry.size());
    }
    check_space(destination, total)?;
    let mut progress = ByteProgress::new(observer, Phase::Extracting, total);
    for (index, encrypted) in encrypted.into_iter().enumerate() {
        let entry = match (encrypted, password) {
            (true, Some(password)) => archive.by_index_decrypt(index, password.as_bytes()),
            _ => archive.by_index(index),
        };
        let mut entry = entry.map_err(|error| zip_error(path, error, password))?;
        let name = entry.name().to_owned();
        let target = safe_join(destination, &name)?;
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|error| InstallError::io(&target, error))?;
            continue;
        }
        progress.set_detail(name);
        match write_stream(&mut entry, &target, &mut progress) {
            // The password check of ZipCrypto lets 1 wrong password in 256 through: the
            // data then fails its checksum.
            Err(InstallError::Archive { .. }) if encrypted => {
                return Err(InstallError::WrongPassword(path.to_path_buf()));
            }
            result => result?,
        }
    }
    progress.finish();
    Ok(())
}

fn sevenz_error(path: &Path, error: sevenz_rust2::Error, password: Option<&str>) -> InstallError {
    match error {
        sevenz_rust2::Error::PasswordRequired | sevenz_rust2::Error::MaybeBadPassword(_) => {
            password_error(path, password)
        }
        other => InstallError::Archive {
            path: path.to_path_buf(),
            message: other.to_string(),
        },
    }
}

fn extract_7z(
    path: &Path,
    destination: &Path,
    observer: &dyn Observer,
    password: Option<&str>,
) -> Result<()> {
    let reader = MultiFile::open(&split_volumes(path))?;
    let key = password.map_or_else(sevenz_rust2::Password::empty, sevenz_rust2::Password::from);
    let mut archive = sevenz_rust2::ArchiveReader::new(reader, key)
        .map_err(|error| sevenz_error(path, error, password))?;
    let total: u64 = archive
        .archive()
        .files
        .iter()
        .map(|entry| entry.size)
        .fold(0, u64::saturating_add);
    check_space(destination, total)?;
    let mut progress = ByteProgress::new(observer, Phase::Extracting, total);
    let mut failure: Option<InstallError> = None;
    let result = archive.for_each_entries(|entry, data| {
        let outcome = (|| -> Result<()> {
            if entry.is_anti_item {
                return Ok(());
            }
            let target = safe_join(destination, &entry.name)?;
            if entry.is_directory {
                fs::create_dir_all(&target).map_err(|error| InstallError::io(&target, error))?;
                return Ok(());
            }
            progress.set_detail(entry.name.clone());
            write_stream(data, &target, &mut progress)
        })();
        match outcome {
            Ok(()) => Ok(true),
            Err(error) => {
                failure = Some(error);
                Err(sevenz_rust2::Error::Other(Cow::Borrowed(
                    "extraction aborted",
                )))
            }
        }
    });
    if let Some(error) = failure {
        return Err(error);
    }
    result.map_err(|error| sevenz_error(path, error, password))?;
    progress.finish();
    Ok(())
}

fn rar_error(path: &Path, error: unrar::error::UnrarError, password: Option<&str>) -> InstallError {
    match error.code {
        unrar::error::Code::MissingPassword | unrar::error::Code::BadPassword => {
            password_error(path, password)
        }
        _ => InstallError::Archive {
            path: path.to_path_buf(),
            message: error.to_string(),
        },
    }
}

fn extract_rar(
    path: &Path,
    destination: &Path,
    observer: &dyn Observer,
    password: Option<&str>,
) -> Result<()> {
    if path.to_string_lossy().contains('\0') || destination.to_string_lossy().contains('\0') {
        return Err(InstallError::UnsafePath(
            path.to_string_lossy().into_owned(),
        ));
    }
    let open = || match password {
        Some(password) => unrar::Archive::with_password(path, password.as_bytes()),
        None => unrar::Archive::new(path),
    };
    let error = |error| rar_error(path, error, password);
    let listing = open().open_for_listing().map_err(error)?;
    if listing.has_encrypted_headers() && password.is_none() {
        return Err(InstallError::PasswordProtected(path.to_path_buf()));
    }
    let mut total = 0u64;
    for entry in listing {
        let entry = entry.map_err(error)?;
        if entry.is_encrypted() && password.is_none() {
            return Err(InstallError::PasswordProtected(path.to_path_buf()));
        }
        safe_join(destination, &entry.filename.to_string_lossy())?;
        if !entry.is_split_before() {
            total = total.saturating_add(entry.unpacked_size);
        }
    }
    check_space(destination, total)?;
    let mut progress = ByteProgress::new(observer, Phase::Extracting, total);
    let mut cursor = open().open_for_processing().map_err(error)?;
    loop {
        if progress.cancelled() {
            return Err(InstallError::Cancelled);
        }
        let Some(header) = cursor.read_header().map_err(error)? else {
            break;
        };
        let entry = header.entry();
        let name = entry.filename.to_string_lossy().into_owned();
        let size = entry.unpacked_size;
        let is_file = entry.is_file();
        safe_join(destination, &name)?;
        progress.set_detail(name);
        cursor = if is_file {
            header.extract_with_base(destination).map_err(error)?
        } else {
            header.skip().map_err(error)?
        };
        if is_file {
            progress.add(size);
        }
    }
    progress.finish();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gd-extract-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn multi_file_reads_across_volumes() {
        let dir = temp_dir("multi");
        fs::write(dir.join("data.7z.001"), b"Hello, ").unwrap();
        fs::write(dir.join("data.7z.002"), b"split ").unwrap();
        fs::write(dir.join("data.7z.003"), b"world").unwrap();
        let volumes = split_volumes(&dir.join("data.7z.001"));
        assert_eq!(volumes.len(), 3);
        let mut reader = MultiFile::open(&volumes).unwrap();
        assert_eq!(reader.len(), 18);
        let mut text = String::new();
        reader.read_to_string(&mut text).unwrap();
        assert_eq!(text, "Hello, split world");
        reader.seek(SeekFrom::Start(5)).unwrap();
        let mut buffer = [0u8; 9];
        reader.read_exact(&mut buffer).unwrap();
        assert_eq!(&buffer, b", split w");
        reader.seek(SeekFrom::End(-5)).unwrap();
        let mut tail = String::new();
        reader.read_to_string(&mut tail).unwrap();
        assert_eq!(tail, "world");
        assert!(reader.seek(SeekFrom::Current(-100)).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn single_file_has_one_volume() {
        assert_eq!(
            split_volumes(Path::new("game.zip")),
            vec![PathBuf::from("game.zip")]
        );
        assert_eq!(
            split_volumes(Path::new("game.7z.002")),
            vec![PathBuf::from("game.7z.002")]
        );
    }
}
