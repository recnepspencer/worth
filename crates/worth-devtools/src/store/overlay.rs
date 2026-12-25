//! A copy-on-write [`Media`] over a store directory that never writes it.
//! Reads of an artifact nothing has changed go straight to the directory
//! (opened read-only); the first mutation of an artifact copies it into a
//! private RAM disk, and every later operation on it runs there. So the
//! store's own open sequence — lock, recovery, epoch reservation, tail cut,
//! scrub quarantine, reclamation — runs unchanged, and the directory's
//! bytes stay exactly as they were.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use worth_store::{
    AchievedDurability, Error as StoreError, Media, MediaCounterObserver, MediaOp, RamDisk,
    RamMedia, SyncStrength,
};

/// The store's writer lock file, which `FsMedia` holds exclusively.
const WRITER_LOCK: &str = "lock";

/// The directory read-only, its mutations in RAM.
pub(super) struct OverlayMedia {
    root: PathBuf,
    /// A shared hold on the writer lock while the overlay is locked, so no
    /// writer opens the directory under a reader.
    reader: Mutex<Option<File>>,
    ram: RamMedia,
    /// Artifacts the RAM disk now owns: copied, created or removed there.
    owned: Mutex<BTreeSet<String>>,
}

fn failed(op: MediaOp, name: &str, error: &io::Error) -> StoreError {
    if error.kind() == io::ErrorKind::NotFound {
        return StoreError::NotFound {
            name: name.to_owned(),
        };
    }
    StoreError::Media {
        op,
        name: name.to_owned(),
        kind: error.kind(),
        detail: error.to_string(),
    }
}

/// Whether `segment` is one the store could have named.
fn plain(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && (segment.chars())
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

impl OverlayMedia {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            reader: Mutex::new(None),
            ram: RamMedia::new(&RamDisk::new()),
            owned: Mutex::new(BTreeSet::new()),
        }
    }

    fn owned(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.owned.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_owned(&self, name: &str) -> bool {
        self.owned().contains(name)
    }

    /// The directory path of `name`, refusing one that could leave the root.
    fn source(&self, name: &str) -> Result<PathBuf, StoreError> {
        let mut path = self.root.clone();
        for segment in name.split('/').filter(|segment| !segment.is_empty()) {
            if !plain(segment) {
                return Err(StoreError::InvalidName {
                    name: name.to_owned(),
                    reason: "not a store artifact name",
                });
            }
            path.push(segment);
        }
        Ok(path)
    }

    /// Hands `name` to the RAM disk, first copying its bytes when `copy`.
    fn own(&self, name: &str, copy: bool) -> Result<(), StoreError> {
        let mut owned = self.owned();
        if owned.contains(name) {
            return Ok(());
        }
        if copy {
            match std::fs::read(self.source(name)?) {
                Ok(bytes) => self.ram.atomic_replace(name, &bytes)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(failed(MediaOp::Read, name, &error)),
            }
        }
        owned.insert(name.to_owned());
        Ok(())
    }
}

impl Media for OverlayMedia {
    /// Refuses with `WriterLocked` while a writer holds the directory: what
    /// a live home is writing is no state to report on.
    fn lock(&self) -> Result<worth_store::WriterLease, StoreError> {
        let mut reader = self.reader.lock().unwrap_or_else(PoisonError::into_inner);
        if reader.is_none() {
            match File::open(self.source(WRITER_LOCK)?) {
                Ok(file) => match file.try_lock_shared() {
                    Ok(()) => *reader = Some(file),
                    Err(std::fs::TryLockError::WouldBlock) => return Err(StoreError::WriterLocked),
                    Err(std::fs::TryLockError::Error(error)) => {
                        return Err(failed(MediaOp::Lock, WRITER_LOCK, &error));
                    }
                },
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(failed(MediaOp::Lock, WRITER_LOCK, &error)),
            }
        }
        self.ram.lock()
    }

    /// The directory is never written, so its snapshot readers keep it whole.
    fn exclude_readers(
        &self,
        name: &str,
    ) -> Result<Option<worth_store::ReaderExclusion>, StoreError> {
        self.ram.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, StoreError> {
        if self.is_owned(name) {
            return self.ram.read_range(name, offset, len);
        }
        let fail = |error: io::Error| failed(MediaOp::Read, name, &error);
        let mut file = File::open(self.source(name)?).map_err(fail)?;
        file.seek(SeekFrom::Start(offset)).map_err(fail)?;
        let mut bytes = vec![0; len];
        file.read_exact(&mut bytes).map_err(|error| {
            if error.kind() != io::ErrorKind::UnexpectedEof {
                return fail(error);
            }
            StoreError::Corrupt {
                name: name.to_owned(),
                offset,
                reason: "read past the end",
            }
        })?;
        Ok(bytes)
    }

    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), StoreError> {
        self.own(name, true)?;
        self.ram.write_at(name, offset, bytes)
    }

    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, StoreError> {
        self.own(name, true)?;
        self.ram.append(name, bytes)
    }

    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, StoreError> {
        self.own(name, true)?;
        self.ram.sync(name, strength)
    }

    fn sync_namespace(&self, dir: &str) -> Result<(), StoreError> {
        self.ram.sync_namespace(dir)
    }

    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.own(name, false)?;
        self.ram.atomic_replace(name, bytes)
    }

    fn truncate(&self, name: &str, len: u64) -> Result<(), StoreError> {
        self.own(name, true)?;
        self.ram.truncate(name, len)
    }

    fn remove(&self, name: &str) -> Result<(), StoreError> {
        self.own(name, false)?;
        self.ram.remove(name)
    }

    /// The directory's entries the RAM disk does not own, and the RAM
    /// disk's own: an artifact removed in RAM is gone from the listing.
    fn list(&self, dir: &str) -> Result<Vec<String>, StoreError> {
        let mut names: BTreeSet<String> = self.ram.list(dir)?.into_iter().collect();
        let entries = match std::fs::read_dir(self.source(dir)?) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(names.into_iter().collect())
            }
            Err(error) => return Err(failed(MediaOp::List, dir, &error)),
        };
        let owned = self.owned();
        for entry in entries {
            let entry = entry.map_err(|error| failed(MediaOp::List, dir, &error))?;
            let Some(name) = entry
                .file_name()
                .to_str()
                .filter(|name| plain(name))
                .map(str::to_owned)
            else {
                continue;
            };
            let full = if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            let directory = entry.file_type().is_ok_and(|kind| kind.is_dir());
            // The writer lock is the media's own, never a store artifact.
            if full == WRITER_LOCK {
                continue;
            }
            if directory || !owned.contains(&full) {
                names.insert(name);
            }
        }
        Ok(names.into_iter().collect())
    }

    fn stat(&self, name: &str) -> Result<Option<u64>, StoreError> {
        if self.is_owned(name) {
            return self.ram.stat(name);
        }
        match std::fs::metadata(self.source(name)?) {
            Ok(meta) if meta.is_file() => Ok(Some(meta.len())),
            Ok(_) => Ok(None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(failed(MediaOp::Stat, name, &error)),
        }
    }

    fn observer(&self) -> MediaCounterObserver {
        self.ram.observer()
    }
}

/// Every file under `root` with its length and CRC32C, in path order: two
/// equal fingerprints mean no byte of the directory changed in between.
pub(super) fn fingerprint(root: &Path) -> io::Result<Vec<(PathBuf, u64, u32)>> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let bytes = std::fs::read(&path)?;
                let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                files.push((path, len, worth_store::crc32c(&bytes)));
            }
        }
    }
    files.sort();
    Ok(files)
}
