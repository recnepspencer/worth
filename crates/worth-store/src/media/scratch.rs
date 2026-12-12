//! Private storage for offline verification. Names exist only in this map.
//! The OS unlinks anonymous files on Unix and deletes them on last close
//! on Windows, even on process exit. No scratch namespace can be reopened
//! or confused with either a Home or an archive.
use super::counters::MediaCounters;
use super::os_synchronization::{read_exact_at, write_all_at};
use crate::{
    AchievedDurability, Error, Media, MediaCounterObserver, MediaOp, SyncStrength, WriterLease,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Cursor, Write};
use std::sync::{atomic::AtomicBool, Arc, Mutex};
use worth_id::usize_to_u64;

// Shared by all artifacts of a scratch device, including the WAL indexes.
// Once an artifact spills it remains on disk. No file handle or recoverable
// name ever leaves this private media implementation.
const RESIDENT: u64 = 1 << 20;

#[derive(Default)]
pub(crate) struct ScratchMedia {
    writer: Arc<AtomicBool>,
    files: Mutex<Files>,
    counters: Arc<MediaCounters>,
}

#[derive(Default)]
struct Files {
    entries: BTreeMap<String, Artifact>,
    resident: u64,
}

#[derive(Default)]
struct Artifact {
    data: Vec<u8>,
    spill: Option<File>,
    len: u64,
}

fn anonymous() -> io::Result<File> {
    // On Windows tempfile creates an exclusive handle with
    // FILE_FLAG_DELETE_ON_CLOSE. Creation requires delete access.
    let file = tempfile::tempfile()?;
    #[cfg(unix)]
    {
        // tempfile's fallback attempts an unlink, but can ignore failure.
        // Check the open inode before writing even one byte.
        use std::os::unix::fs::MetadataExt;
        if file.metadata()?.nlink() != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "recovery scratch still has a directory entry",
            ));
        }
    }
    Ok(file)
}

impl Artifact {
    fn read(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        if offset
            .checked_add(usize_to_u64(len))
            .is_none_or(|end| end > self.len)
        {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if let Some(file) = &self.spill {
            let mut bytes = vec![0; len];
            read_exact_at(file, &mut bytes, offset)?;
            return Ok(bytes);
        }
        let start = usize::try_from(offset).map_err(|_| io::ErrorKind::InvalidInput)?;
        Ok(self
            .data
            .get(start..start + len)
            .ok_or(io::ErrorKind::UnexpectedEof)?
            .to_vec())
    }

    fn write(&mut self, resident: &mut u64, offset: u64, bytes: &[u8]) -> io::Result<()> {
        let end = offset
            .checked_add(usize_to_u64(bytes.len()))
            .ok_or(io::ErrorKind::InvalidInput)?;
        if self.spill.is_none() && end.saturating_sub(self.len) > RESIDENT - *resident {
            let file = anonymous()?;
            write_all_at(&file, &self.data, 0)?;
            self.spill = Some(file);
            self.data = Vec::new();
            *resident -= self.len;
        }
        if let Some(file) = &self.spill {
            write_all_at(file, bytes, offset)?;
        } else {
            let mut cursor = Cursor::new(&mut self.data);
            cursor.set_position(offset);
            cursor.write_all(bytes)?;
            *resident += end.saturating_sub(self.len);
        }
        self.len = self.len.max(end);
        Ok(())
    }
}

impl Files {
    fn remove(&mut self, name: &str) {
        if let Some(old) = self.entries.remove(name) {
            self.resident -= usize_to_u64(old.data.len());
        }
    }
    fn get(&self, name: &str) -> Result<&Artifact, Error> {
        self.entries.get(name).ok_or_else(|| Error::NotFound {
            name: name.to_owned(),
        })
    }
}

impl ScratchMedia {
    // Serialize seeks, including simultaneous Windows inspection readers.
    fn locked(&self) -> Result<std::sync::MutexGuard<'_, Files>, Error> {
        self.files.lock().map_err(|_| Error::Poisoned)
    }

    fn write(
        &self,
        name: &str,
        op: MediaOp,
        offset: Option<u64>,
        bytes: &[u8],
    ) -> Result<u64, Error> {
        let mut files = self.locked()?;
        let Files { entries, resident } = &mut *files;
        let mut replacement = Artifact::default();
        let item = if op == MediaOp::AtomicReplace {
            &mut replacement
        } else {
            entries.entry(name.to_owned()).or_default()
        };
        let at = offset.unwrap_or(item.len);
        item.write(resident, at, bytes).map_err(|e| {
            // A missing temp directory is a storage failure, not a missing
            // archive artifact.
            let e = if e.kind() == io::ErrorKind::NotFound {
                io::Error::other(e)
            } else {
                e
            };
            Error::io(op, "recovery scratch", &e)
        })?;
        if op == MediaOp::AtomicReplace {
            files.remove(name);
            files.entries.insert(name.to_owned(), replacement);
        }
        Ok(at)
    }
}

impl Media for ScratchMedia {
    fn lock(&self) -> Result<WriterLease, Error> {
        WriterLease::acquire(&self.writer)
    }
    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        let bytes = self
            .locked()?
            .get(name)?
            .read(offset, len)
            .map_err(|e| Error::io(MediaOp::Read, name, &e))?;
        self.counters.read(len);
        Ok(bytes)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.write(name, MediaOp::Write, Some(offset), bytes)?;
        self.counters.write(bytes.len());
        Ok(())
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        let offset = self.write(name, MediaOp::Append, None, bytes)?;
        self.counters.write(bytes.len());
        Ok(offset)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        // Like RamMedia, model the Store's barriers locally. Every write
        // already survives for the entire lifetime of this private device.
        // No Home or archive can publish a receipt on this device.
        self.locked()?.get(name)?;
        self.counters.sync(strength);
        Ok(AchievedDurability::PowerLoss)
    }
    fn sync_namespace(&self, _dir: &str) -> Result<(), Error> {
        self.counters.namespace_sync();
        Ok(())
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.write(name, MediaOp::AtomicReplace, Some(0), bytes)?;
        self.counters.atomic_replace(bytes.len());
        Ok(())
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        let mut files = self.locked()?;
        let Files { entries, resident } = &mut *files;
        let item = entries.get_mut(name).ok_or_else(|| Error::NotFound {
            name: name.to_owned(),
        })?;
        if len > item.len {
            return Err(Error::corrupt(name, len, "scratch truncation past end"));
        }
        if let Some(file) = &item.spill {
            file.set_len(len)
                .map_err(|e| Error::io(MediaOp::Truncate, name, &e))?;
        } else {
            item.data
                .truncate(usize::try_from(len).map_err(|_| Error::Exhausted)?);
            item.data.shrink_to_fit();
            *resident -= item.len - len;
        }
        item.len = len;
        self.counters.truncation();
        Ok(())
    }
    fn remove(&self, name: &str) -> Result<(), Error> {
        self.locked()?.remove(name);
        self.counters.removal();
        Ok(())
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        let mut names = BTreeSet::new();
        for name in self.locked()?.entries.keys() {
            if let Some(rest) = name.strip_prefix(&prefix) {
                names.insert(rest.split('/').next().unwrap_or(rest).to_owned());
            }
        }
        Ok(names.into_iter().collect())
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        Ok(self.locked()?.entries.get(name).map(|file| file.len))
    }
    fn observer(&self) -> MediaCounterObserver {
        MediaCounterObserver::new(self.counters.clone())
    }
}
