//! Archive extraction (ZIP, 7z, RAR, split volumes) with our own libraries.

use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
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
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| InstallError::io(parent, error))?;
    }
    let mut output = File::create(target).map_err(|error| InstallError::io(target, error))?;
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        if progress.cancelled() {
            return Err(InstallError::Cancelled);
        }
        let read = reader
            .read(&mut buffer)
            .map_err(|error| InstallError::Archive {
                path: target.to_path_buf(),
                message: error.to_string(),
            })?;
        if read == 0 {
            break;
        }
        output
            .write_all(&buffer[..read])
            .map_err(|error| InstallError::io(target, error))?;
        progress.add(read as u64);
    }
    output
        .flush()
        .map_err(|error| InstallError::io(target, error))
}

fn check_space(destination: &Path, needed: u64) -> Result<()> {
    if let Some(available) = crate::platform::free_space(destination)
        && needed > available
    {
        return Err(InstallError::NotEnoughSpace { needed, available });
    }
    Ok(())
}

/// Extracts an archive into `destination` (created if needed).
pub fn extract(
    kind: InstallerKind,
    archive: &Path,
    destination: &Path,
    observer: &dyn Observer,
) -> Result<()> {
    fs::create_dir_all(destination).map_err(|error| InstallError::io(destination, error))?;
    match kind {
        InstallerKind::Zip => extract_zip(archive, destination, observer),
        InstallerKind::SevenZip => extract_7z(archive, destination, observer),
        InstallerKind::Rar => extract_rar(archive, destination, observer),
        _ => Err(InstallError::Archive {
            path: archive.to_path_buf(),
            message: format!("{} is not an archive", kind.as_str()),
        }),
    }
}

fn zip_error(path: &Path, error: zip::result::ZipError) -> InstallError {
    match error {
        zip::result::ZipError::UnsupportedArchive(zip::result::ZipError::PASSWORD_REQUIRED)
        | zip::result::ZipError::InvalidPassword => {
            InstallError::PasswordProtected(path.to_path_buf())
        }
        other => InstallError::Archive {
            path: path.to_path_buf(),
            message: other.to_string(),
        },
    }
}

fn extract_zip(path: &Path, destination: &Path, observer: &dyn Observer) -> Result<()> {
    let reader = MultiFile::open(&split_volumes(path))?;
    let mut archive = zip::ZipArchive::new(reader).map_err(|error| zip_error(path, error))?;
    let mut total = 0u64;
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|error| zip_error(path, error))?;
        if entry.encrypted() {
            return Err(InstallError::PasswordProtected(path.to_path_buf()));
        }
        total = total.saturating_add(entry.size());
    }
    check_space(destination, total)?;
    let mut progress = ByteProgress::new(observer, Phase::Extracting, total);
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| zip_error(path, error))?;
        let name = entry.name().to_owned();
        let target = safe_join(destination, &name)?;
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|error| InstallError::io(&target, error))?;
            continue;
        }
        progress.set_detail(name);
        write_stream(&mut entry, &target, &mut progress)?;
    }
    progress.finish();
    Ok(())
}

fn sevenz_error(path: &Path, error: sevenz_rust2::Error) -> InstallError {
    match error {
        sevenz_rust2::Error::PasswordRequired | sevenz_rust2::Error::MaybeBadPassword(_) => {
            InstallError::PasswordProtected(path.to_path_buf())
        }
        other => InstallError::Archive {
            path: path.to_path_buf(),
            message: other.to_string(),
        },
    }
}

fn extract_7z(path: &Path, destination: &Path, observer: &dyn Observer) -> Result<()> {
    let reader = MultiFile::open(&split_volumes(path))?;
    let mut archive = sevenz_rust2::ArchiveReader::new(reader, sevenz_rust2::Password::empty())
        .map_err(|error| sevenz_error(path, error))?;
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
    result.map_err(|error| sevenz_error(path, error))?;
    progress.finish();
    Ok(())
}

fn rar_error(path: &Path, error: unrar::error::UnrarError) -> InstallError {
    match error.code {
        unrar::error::Code::MissingPassword | unrar::error::Code::BadPassword => {
            InstallError::PasswordProtected(path.to_path_buf())
        }
        _ => InstallError::Archive {
            path: path.to_path_buf(),
            message: error.to_string(),
        },
    }
}

fn extract_rar(path: &Path, destination: &Path, observer: &dyn Observer) -> Result<()> {
    if path.to_string_lossy().contains('\0') || destination.to_string_lossy().contains('\0') {
        return Err(InstallError::UnsafePath(
            path.to_string_lossy().into_owned(),
        ));
    }
    let listing = unrar::Archive::new(path)
        .open_for_listing()
        .map_err(|error| rar_error(path, error))?;
    if listing.has_encrypted_headers() {
        return Err(InstallError::PasswordProtected(path.to_path_buf()));
    }
    let mut total = 0u64;
    for entry in listing {
        let entry = entry.map_err(|error| rar_error(path, error))?;
        if entry.is_encrypted() {
            return Err(InstallError::PasswordProtected(path.to_path_buf()));
        }
        safe_join(destination, &entry.filename.to_string_lossy())?;
        if !entry.is_split_before() {
            total = total.saturating_add(entry.unpacked_size);
        }
    }
    check_space(destination, total)?;
    let mut progress = ByteProgress::new(observer, Phase::Extracting, total);
    let mut cursor = unrar::Archive::new(path)
        .open_for_processing()
        .map_err(|error| rar_error(path, error))?;
    loop {
        if progress.cancelled() {
            return Err(InstallError::Cancelled);
        }
        let Some(header) = cursor
            .read_header()
            .map_err(|error| rar_error(path, error))?
        else {
            break;
        };
        let entry = header.entry();
        let name = entry.filename.to_string_lossy().into_owned();
        let size = entry.unpacked_size;
        let is_file = entry.is_file();
        safe_join(destination, &name)?;
        progress.set_detail(name);
        cursor = if is_file {
            header
                .extract_with_base(destination)
                .map_err(|error| rar_error(path, error))?
        } else {
            header.skip().map_err(|error| rar_error(path, error))?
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
