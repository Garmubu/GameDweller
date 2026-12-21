//! Storage of a torrent. Unlike the storage of `librqbit`, a file left out of the download
//! is never created: the bytes received with a neighbouring piece go to a `.parts` file in
//! the data folder, where they can still be read to check and share the piece.

use std::any::TypeId;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};

use anyhow::Context;
use gd_common::sync::lock;
use librqbit::storage::filesystem::FilesystemStorageFactory;
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{ManagedTorrentShared, TorrentMetadata};

/// Where the bytes of one file of a torrent go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Slot {
    /// A wanted file, at its place.
    File(PathBuf),
    /// A file left out: its bytes are kept in the `.parts` file, from this position.
    Parts(u64),
    /// Padding: zeros, never written.
    Padding,
}

/// The files of one torrent.
#[derive(Debug, Clone)]
pub(crate) struct Layout {
    pub slots: Vec<Slot>,
    /// The `.parts` file of the torrent.
    pub parts: PathBuf,
    /// Only reads existing files: nothing is created, resized or written (cross-seed).
    pub read_only: bool,
}

#[derive(Clone)]
pub(crate) struct SafeStorageFactory(pub Arc<Layout>);

impl StorageFactory for SafeStorageFactory {
    type Storage = SafeStorage;

    fn create(
        &self,
        _shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> anyhow::Result<SafeStorage> {
        anyhow::ensure!(
            metadata.file_infos.len() == self.0.slots.len(),
            "the files of the torrent do not match"
        );
        Ok(SafeStorage::new(self.0.clone()))
    }

    /// The session persistence, which keeps the pieces already checked from one start to the
    /// next, only accepts its own storage: a storage in front of it says so.
    fn is_type_id(&self, type_id: TypeId) -> bool {
        type_id == TypeId::of::<FilesystemStorageFactory>()
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

pub(crate) struct SafeStorage {
    layout: Arc<Layout>,
    /// One per file, open once the storage is initialized (wanted files only).
    files: RwLock<Vec<Option<File>>>,
    parts: Arc<Mutex<Option<Arc<File>>>>,
}

fn read<T>(value: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    value.read().unwrap_or_else(|e| e.into_inner())
}

fn write<T>(value: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    value.write().unwrap_or_else(|e| e.into_inner())
}

impl SafeStorage {
    fn new(layout: Arc<Layout>) -> Self {
        Self {
            layout,
            files: RwLock::new(Vec::new()),
            parts: Arc::default(),
        }
    }

    fn slot(&self, file_id: usize) -> anyhow::Result<&Slot> {
        self.layout.slots.get(file_id).context("no such file")
    }

    /// The `.parts` file, created on the first byte of a file left out.
    fn parts(&self, create: bool) -> anyhow::Result<Arc<File>> {
        let mut parts = lock(&self.parts);
        if let Some(file) = parts.as_ref() {
            return Ok(file.clone());
        }
        if let Some(folder) = self.layout.parts.parent()
            && create
        {
            std::fs::create_dir_all(folder)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(!self.layout.read_only)
            .create(create && !self.layout.read_only)
            .truncate(false)
            .open(&self.layout.parts)
            .with_context(|| format!("error opening {:?}", self.layout.parts))?;
        if create {
            mark_sparse(&file);
        }
        let file = Arc::new(file);
        *parts = Some(file.clone());
        Ok(file)
    }

    fn open(&self, path: &Path) -> anyhow::Result<Option<File>> {
        if self.layout.read_only {
            // a missing file is simply data the torrent does not have
            return Ok(File::open(path).ok());
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)
                .with_context(|| format!("error creating {folder:?}"))?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .with_context(|| format!("error opening {path:?}"))?;
        mark_sparse(&file);
        Ok(Some(file))
    }

    fn with_file<R>(
        &self,
        file_id: usize,
        act: impl FnOnce(&File) -> std::io::Result<R>,
    ) -> anyhow::Result<R> {
        let files = read(&self.files);
        let file = files
            .get(file_id)
            .and_then(Option::as_ref)
            .context("the file is not open")?;
        Ok(act(file)?)
    }
}

impl TorrentStorage for SafeStorage {
    fn init(
        &mut self,
        _shared: &ManagedTorrentShared,
        _metadata: &TorrentMetadata,
    ) -> anyhow::Result<()> {
        let files = self
            .layout
            .slots
            .iter()
            .map(|slot| match slot {
                Slot::File(path) => self.open(path),
                _ => Ok(None),
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        *write(&self.files) = files;
        Ok(())
    }

    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        match self.slot(file_id)? {
            Slot::File(_) => self.with_file(file_id, |file| read_at(file, offset, buf)),
            Slot::Parts(base) => Ok(read_at(self.parts(false)?.as_ref(), base + offset, buf)?),
            Slot::Padding => {
                buf.fill(0);
                Ok(())
            }
        }
    }

    fn pwrite_all(&self, file_id: usize, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        anyhow::ensure!(!self.layout.read_only, "these files are only shared");
        match self.slot(file_id)? {
            Slot::File(_) => self.with_file(file_id, |file| write_at(file, offset, buf)),
            Slot::Parts(base) => Ok(write_at(self.parts(true)?.as_ref(), base + offset, buf)?),
            Slot::Padding => Ok(()),
        }
    }

    /// The files are deleted by the engine, from its own list of safe paths.
    fn remove_file(&self, _file_id: usize, _filename: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    fn remove_directory_if_empty(&self, _path: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    fn ensure_file_length(&self, file_id: usize, length: u64) -> anyhow::Result<()> {
        match self.slot(file_id)? {
            Slot::File(_) if !self.layout.read_only => {
                self.with_file(file_id, |file| file.set_len(length))
            }
            _ => Ok(()),
        }
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        Ok(Box::new(Self {
            layout: self.layout.clone(),
            files: RwLock::new(std::mem::take(&mut *write(&self.files))),
            parts: self.parts.clone(),
        }))
    }
}

/// Marks a file as sparse, so that writing far into it does not fill the disk with zeros.
/// A file system that cannot do it keeps a normal file.
#[cfg(windows)]
fn mark_sparse(file: &File) {
    use std::os::windows::io::AsRawHandle;

    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::FSCTL_SET_SPARSE;

    let mut returned = 0u32;
    // SAFETY: the handle belongs to `file`, open for the whole call, and no buffer is passed.
    let result = unsafe {
        DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            FSCTL_SET_SPARSE,
            None,
            0,
            None,
            0,
            Some(&mut returned),
            None,
        )
    };
    if let Err(error) = result {
        tracing::debug!("the file system has no sparse files: {error}");
    }
}

#[cfg(not(windows))]
fn mark_sparse(_file: &File) {}

#[cfg(windows)]
fn read_at(file: &File, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;

    let mut done = 0;
    while done < buf.len() {
        match file.seek_read(&mut buf[done..], offset + done as u64)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            read => done += read,
        }
    }
    Ok(())
}

#[cfg(windows)]
fn write_at(file: &File, offset: u64, buf: &[u8]) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;

    let mut done = 0;
    while done < buf.len() {
        match file.seek_write(&buf[done..], offset + done as u64)? {
            0 => return Err(std::io::ErrorKind::WriteZero.into()),
            written => done += written,
        }
    }
    Ok(())
}

#[cfg(unix)]
fn read_at(file: &File, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

#[cfg(unix)]
fn write_at(file: &File, offset: u64, buf: &[u8]) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, buf, offset)
}
