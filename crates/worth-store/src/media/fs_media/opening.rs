//! Directory acquisition and the single writer lock shared by all opens.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use cap_std::fs::Dir;

#[cfg(windows)]
use super::windows_namespace;
use super::{ArtifactAppendHandleCache, FsMedia, LOCK_NAME};
use crate::{DirectoryMode, Error, MediaOp};

impl FsMedia {
    pub(crate) fn archive_directory(path: &Path, mode: DirectoryMode) -> Result<Self, Error> {
        for component in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
            if component.as_os_str().is_empty() {
                continue;
            }
            match std::fs::symlink_metadata(component) {
                Ok(metadata) => {
                    if !metadata.is_dir() {
                        return Err(Error::DirectoryOccupied);
                    }
                    #[cfg(windows)]
                    {
                        use std::os::windows::fs::MetadataExt;
                        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
                        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                            return Err(Error::DirectoryOccupied);
                        }
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(Error::io(
                        MediaOp::Lock,
                        &path.display().to_string(),
                        &error,
                    ))
                }
            }
        }
        let mut media = Self::open_path(path, Some(mode))?;
        media.archive = true;
        media.require_plain_files()?;
        Ok(media)
    }

    pub(crate) fn require_plain_files(&self) -> Result<(), Error> {
        let fail = |error| Error::io(MediaOp::List, "", &error);
        for entry in self.root.entries().map_err(fail)? {
            let entry = entry.map_err(fail)?;
            if !entry.file_type().map_err(fail)?.is_file() {
                return Err(Error::DirectoryOccupied);
            }
        }
        Ok(())
    }

    /// Opens (creating if missing) the directory at `path` as media.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::open_path(path.as_ref(), None)
    }

    pub(crate) fn open_path(path: &Path, mode: Option<DirectoryMode>) -> Result<Self, Error> {
        let display = path.display().to_string();
        if mode != Some(DirectoryMode::ExistingOnly) {
            #[cfg(windows)]
            windows_namespace::require_creation_volume(path)
                .map_err(|e| Error::io(MediaOp::SyncNamespace, &display, &namespace_error(e)))?;
            std::fs::create_dir_all(path).map_err(|e| Error::io(MediaOp::Lock, &display, &e))?;
        }
        let root = Dir::open_ambient_dir(path, cap_std::ambient_authority())
            .map_err(|e| Error::io(MediaOp::Lock, &display, &e))?;
        #[cfg(windows)]
        windows_namespace::require_local_ntfs(&root)
            .map_err(|e| Error::io(MediaOp::SyncNamespace, &display, &namespace_error(e)))?;
        Ok(Self {
            root,
            archive: false,
            mode,
            lock: Mutex::new(None),
            writer: Arc::default(),
            known_dirs: Mutex::new(BTreeSet::from([String::new()])),
            appends: ArtifactAppendHandleCache::default(),
            counters: Arc::default(),
            staging: AtomicU64::new(0),
        })
    }

    /// Read through one descriptor across atomic replacement.
    pub(crate) fn published(&self, name: &str) -> Result<Vec<u8>, Error> {
        self.check(name)?;
        use std::io::Read;
        let fail = |e| Error::io(MediaOp::Read, name, &e);
        let mut file = self
            .open_file(name, cap_std::fs::OpenOptions::new().read(true))
            .map_err(fail)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(fail)?;
        self.counters.read(bytes.len());
        Ok(bytes)
    }

    // Inspect raw names, including entries outside the storage alphabet.
    fn require_vacant(&self, locked: bool) -> Result<(), Error> {
        let fail = |e| Error::io(MediaOp::List, "", &e);
        for entry in self.root.entries().map_err(fail)? {
            if entry.map_err(fail)?.file_name() != LOCK_NAME || !locked {
                return Err(Error::DirectoryOccupied);
            }
        }
        Ok(())
    }

    pub(super) fn lock_directory(&self) -> Result<(), Error> {
        let mut held = Self::guard(&self.lock);
        if held.is_some() {
            return Ok(());
        }
        let mut options = Self::retained_file();
        match self.mode {
            Some(DirectoryMode::ExistingOnly) => {
                options.create(false);
            }
            // Do not add a lock file to an unrelated directory. This check
            // cannot authorize creation: check again under the writer lock.
            Some(DirectoryMode::CreateOnly) => {
                self.require_vacant(false)?;
                options.create_new(true);
            }
            None => {}
        }
        let file = self.open_file(LOCK_NAME, &options).map_err(|e| {
            if self.mode == Some(DirectoryMode::CreateOnly)
                && e.kind() == std::io::ErrorKind::AlreadyExists
            {
                Error::DirectoryOccupied
            } else {
                Error::io(MediaOp::Lock, LOCK_NAME, &e)
            }
        })?;
        match file.try_lock() {
            Ok(()) => {
                if self.mode == Some(DirectoryMode::CreateOnly) {
                    self.require_vacant(true)?;
                }
                *held = Some(file);
                Ok(())
            }
            Err(std::fs::TryLockError::WouldBlock) => Err(Error::WriterLocked),
            Err(std::fs::TryLockError::Error(e)) => Err(Error::io(MediaOp::Lock, LOCK_NAME, &e)),
        }
    }
}

/// Whether an entry is the media's own, not an artifact.
pub(super) fn private(name: &str) -> bool {
    #[cfg(windows)]
    if windows_namespace::is_tombstone(name) {
        return true;
    }
    name == LOCK_NAME
}

/// A path failure after opening the directory cannot establish absence.
pub(super) fn namespace_error(error: std::io::Error) -> std::io::Error {
    if error.kind() == std::io::ErrorKind::NotFound {
        return std::io::Error::other(error);
    }
    error
}
