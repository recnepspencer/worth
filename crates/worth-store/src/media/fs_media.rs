//! Production [`Media`] over one directory of a real filesystem.

#[cfg(windows)]
mod windows_namespace;

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

#[cfg(windows)]
use cap_std::fs::OpenOptionsExt;
use cap_std::fs::{Dir, OpenOptions};
use worth_id::usize_to_u64;

use crate::media::append_handles::{AppendHandle, ArtifactAppendHandleCache};
use crate::media::counters::MediaCounters;
use crate::media::os_synchronization::{flush_directory, flush_file, read_exact_at, write_all_at};
use crate::media::seam::parent_of;
use crate::{AchievedDurability, Error, Media, MediaCounterObserver, MediaOp, SyncStrength};

/// The artifact that carries the exclusive mutation lock.
const LOCK_NAME: &str = "lock";

fn validate_path(name: &str) -> Result<(), Error> {
    super::seam::validate_name(name)?;
    #[cfg(windows)]
    windows_namespace::validate_components(name)?;
    Ok(())
}

/// A directory on a real filesystem.
///
/// Every path is resolved through a `cap_std` directory handle, so no name
/// can escape the root (no `..`, no absolute paths, no symlink walk-outs).
/// Full syncs use `F_FULLFSYNC` on macOS; directories are synced whenever a
/// name in them is published, removed, or created with a new parent
/// directory. One handle at a time holds the `lock` artifact's exclusive
/// lock, so a second writer on the same directory is refused.
///
/// Windows requires local NTFS with a volume GUID, an unambiguous DOS
/// path and writable directories. Both strengths use `FlushFileBuffers`.
/// Hardware must honor cache flushes. Device names, trailing dots and
/// reparse points beneath the root are refused.
pub struct FsMedia {
    root: Dir,
    lock: Mutex<Option<File>>,
    known_dirs: Mutex<BTreeSet<String>>,
    appends: ArtifactAppendHandleCache,
    counters: Arc<MediaCounters>,
    /// Numbers `atomic_replace` staging files, so concurrent replaces (of
    /// one name or many) never share one.
    staging: AtomicU64,
}

impl FsMedia {
    /// Opens (creating if missing) the directory at `path` as media.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::open_path(path.as_ref())
    }

    fn open_path(path: &Path) -> Result<Self, Error> {
        let display = path.display().to_string();
        std::fs::create_dir_all(path).map_err(|e| Error::io(MediaOp::Lock, &display, &e))?;
        let root = Dir::open_ambient_dir(path, cap_std::ambient_authority())
            .map_err(|e| Error::io(MediaOp::Lock, &display, &e))?;
        #[cfg(windows)]
        windows_namespace::require_local_ntfs(&root)
            .map_err(|e| Error::io(MediaOp::SyncNamespace, &display, &namespace_error(e)))?;
        Ok(Self {
            root,
            lock: Mutex::new(None),
            known_dirs: Mutex::new(BTreeSet::from([String::new()])),
            appends: ArtifactAppendHandleCache::default(),
            counters: Arc::default(),
            staging: AtomicU64::new(0),
        })
    }

    fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(unix)]
    fn directory(&self, dir: &str) -> io::Result<Dir> {
        self.root.open_dir(if dir.is_empty() { "." } else { dir })
    }

    #[cfg(unix)]
    fn open_file(&self, name: &str, options: &OpenOptions) -> io::Result<File> {
        Ok(self.root.open_with(name, options)?.into_std())
    }

    fn read_write(create: bool) -> OpenOptions {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(create);
        options
    }

    /// Creates the missing parent directories of `name`, syncing each new
    /// directory's own parent so the new directory survives a crash. A
    /// directory another thread (or an earlier process) created is synced
    /// too before it is remembered, so no artifact is published under a
    /// directory whose own entry may not be durable yet.
    fn ensure_parent(&self, name: &str) -> io::Result<()> {
        let parent = parent_of(name);
        if Self::guard(&self.known_dirs).contains(parent) {
            return Ok(());
        }
        let mut prefix = String::new();
        for segment in parent.split('/') {
            let above = prefix.clone();
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(segment);
            if Self::guard(&self.known_dirs).contains(&prefix) {
                continue;
            }
            let dir = self.directory(&above)?;
            match dir.create_dir(segment) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    #[cfg(windows)]
                    windows_namespace::require_directory(&dir, segment)?;
                }
                Err(e) => return Err(namespace_error(e)),
            }
            self.flush_dir(&dir)?;
            Self::guard(&self.known_dirs).insert(prefix.clone());
        }
        Ok(())
    }

    fn flush_dir(&self, dir: &Dir) -> io::Result<()> {
        flush_directory(dir).map_err(namespace_error)?;
        self.counters.namespace_sync();
        Ok(())
    }

    /// Writes and fully syncs a fresh staging file. A file of the same name
    /// can only be left over from a crashed process (this media holds the
    /// writer lock and numbers its own), so it is replaced.
    fn stage(dir: &Dir, staged: &str, bytes: &[u8]) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = match dir.open_with(staged, &options) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                dir.remove_file(staged)?;
                dir.open_with(staged, &options)?
            }
            opened => opened?,
        }
        .into_std();
        file.write_all(bytes)?;
        flush_file(&file, SyncStrength::Full)?;
        Ok(())
    }

    fn check(&self, name: &str) -> Result<(), Error> {
        validate_path(name)?;
        if name == LOCK_NAME {
            return Err(Error::InvalidName {
                name: name.to_owned(),
                reason: "reserved for the mutation lock",
            });
        }
        Ok(())
    }
}

impl Media for FsMedia {
    fn lock(&self) -> Result<(), Error> {
        let mut held = Self::guard(&self.lock);
        if held.is_some() {
            return Ok(());
        }
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true);
        #[cfg(windows)]
        {
            use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
            // Keep another process from unlinking the locked file and locking a new one.
            options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        }
        let file = self
            .open_file(LOCK_NAME, &options)
            .map_err(|e| Error::io(MediaOp::Lock, LOCK_NAME, &e))?;
        match file.try_lock() {
            Ok(()) => {
                *held = Some(file);
                Ok(())
            }
            Err(std::fs::TryLockError::WouldBlock) => Err(Error::WriterLocked),
            Err(std::fs::TryLockError::Error(e)) => Err(Error::io(MediaOp::Lock, LOCK_NAME, &e)),
        }
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.check(name)?;
        let fail = |e: &io::Error| Error::io(MediaOp::Read, name, e);
        let file = self
            .open_file(name, OpenOptions::new().read(true))
            .map_err(|e| fail(&e))?;
        let mut bytes = vec![0; len];
        read_exact_at(&file, &mut bytes, offset).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                Error::corrupt(name, offset, "read past the end")
            } else {
                fail(&e)
            }
        })?;
        self.counters.read(len);
        Ok(bytes)
    }

    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.check(name)?;
        let fail = |e: io::Error| Error::io(MediaOp::Write, name, &e);
        self.ensure_parent(name).map_err(fail)?;
        if let Some(handle) = self.appends.get(name) {
            let mut handle = Self::guard(&handle);
            write_all_at(&handle.file, bytes, offset).map_err(fail)?;
            handle.len = handle.len.max(offset + usize_to_u64(bytes.len()));
        } else {
            let file = self
                .open_file(name, &Self::read_write(true))
                .map_err(fail)?;
            write_all_at(&file, bytes, offset).map_err(fail)?;
        }
        self.counters.write(bytes.len());
        Ok(())
    }

    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.check(name)?;
        let fail = |e: io::Error| Error::io(MediaOp::Append, name, &e);
        self.ensure_parent(name).map_err(fail)?;
        let handle = self
            .appends
            .get_or_open(name, || {
                let file = self.open_file(name, &Self::read_write(true))?;
                let len = file.metadata()?.len();
                Ok(AppendHandle { file, len })
            })
            .map_err(fail)?;
        let mut handle = Self::guard(&handle);
        let offset = handle.len;
        write_all_at(&handle.file, bytes, offset).map_err(fail)?;
        handle.len = offset + usize_to_u64(bytes.len());
        self.counters.write(bytes.len());
        Ok(offset)
    }

    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.check(name)?;
        let fail = |e: io::Error| Error::io(MediaOp::Sync, name, &e);
        let achieved = match self.appends.get(name) {
            Some(handle) => flush_file(&Self::guard(&handle).file, strength).map_err(fail)?,
            None => {
                let file = self
                    .open_file(name, OpenOptions::new().read(true).write(cfg!(windows)))
                    .map_err(fail)?;
                flush_file(&file, strength).map_err(fail)?
            }
        };
        self.counters.sync(strength);
        Ok(achieved)
    }

    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        if !dir.is_empty() {
            validate_path(dir)?;
        }
        self.directory(dir)
            .and_then(|pinned| self.flush_dir(&pinned))
            .map_err(|e| Error::io(MediaOp::SyncNamespace, dir, &e))
    }

    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.check(name)?;
        let fail = |e: io::Error| Error::io(MediaOp::AtomicReplace, name, &e);
        self.ensure_parent(name).map_err(fail)?;
        self.appends.forget(name);
        let (parent, leaf) = name.rsplit_once('/').unwrap_or(("", name));
        let dir = self.directory(parent).map_err(fail)?;
        let staged = format!(
            "{leaf}.{}.tmp",
            self.staging.fetch_add(1, Ordering::Relaxed)
        );
        #[cfg(windows)]
        windows_namespace::check_publication(&dir, leaf, &staged).map_err(fail)?;
        let published =
            Self::stage(&dir, &staged, bytes).and_then(|()| dir.rename(&staged, &dir, leaf));
        if let Err(error) = published {
            // Best-effort cleanup: the publish error is the refusal reported,
            // and a staging file left behind is inert (only `stage` opens
            // `*.tmp` names, and it replaces a leftover).
            drop(dir.remove_file(&staged));
            return Err(fail(namespace_error(error)));
        }
        self.flush_dir(&dir).map_err(fail)?;
        self.counters.atomic_replace(bytes.len());
        Ok(())
    }

    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.check(name)?;
        let fail = |e: &io::Error| Error::io(MediaOp::Truncate, name, e);
        self.appends.forget(name);
        let file = self
            .open_file(name, &Self::read_write(false))
            .map_err(|e| fail(&e))?;
        file.set_len(len).map_err(|e| fail(&e))?;
        flush_file(&file, SyncStrength::Full).map_err(|e| fail(&e))?;
        self.counters.truncation();
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<(), Error> {
        self.check(name)?;
        let fail = |e: io::Error| Error::io(MediaOp::Remove, name, &e);
        self.appends.forget(name);
        let (parent, leaf) = name.rsplit_once('/').unwrap_or(("", name));
        let dir = match self.directory(parent) {
            Ok(dir) => dir,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(fail(error)),
        };
        #[cfg(windows)]
        if !windows_namespace::remove(&dir, leaf).map_err(fail)? {
            return Ok(());
        }
        #[cfg(unix)]
        match dir.remove_file(leaf) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(fail(e)),
        }
        self.flush_dir(&dir).map_err(fail)?;
        self.counters.removal();
        Ok(())
    }

    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        if !dir.is_empty() {
            validate_path(dir)?;
        }
        let fail = |e: io::Error| Error::io(MediaOp::List, dir, &namespace_error(e));
        let directory = match self.directory(dir) {
            Ok(directory) => directory,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(fail(error)),
        };
        let mut names = Vec::new();
        for entry in directory.entries().map_err(fail)? {
            let entry = entry.map_err(fail)?;
            if let Some(name) = entry.file_name().to_str()
                && name != LOCK_NAME
            {
                names.push(name.to_owned());
            }
        }
        names.sort();
        Ok(names)
    }

    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.check(name)?;
        if let Some(handle) = self.appends.get(name) {
            return Ok(Some(Self::guard(&handle).len));
        }
        #[cfg(windows)]
        let metadata = self.artifact_metadata(name);
        #[cfg(unix)]
        let metadata = self.root.metadata(name);
        match metadata {
            Ok(meta) => Ok(Some(meta.len())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(Error::io(MediaOp::Stat, name, &error)),
        }
    }

    fn observer(&self) -> MediaCounterObserver {
        MediaCounterObserver::new(self.counters.clone())
    }
}

/// A path failure after opening the directory cannot establish absence.
fn namespace_error(error: io::Error) -> io::Error {
    if error.kind() == io::ErrorKind::NotFound {
        return io::Error::other(error);
    }
    error
}
