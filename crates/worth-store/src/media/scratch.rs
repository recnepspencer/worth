//! Private storage for offline verification. Names exist only in this map.
//! The OS unlinks anonymous files on Unix and deletes them on last close
//! on Windows, even on process exit. No scratch namespace can be reopened
//! or confused with either a Home or an archive.
use super::counters::MediaCounters;
use super::os_synchronization::{flush_file, read_exact_at, write_all_at};
use crate::{
    AchievedDurability, Error, Media, MediaCounterObserver, MediaOp, SyncStrength, WriterLease,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::sync::{atomic::AtomicBool, Arc, Mutex};

#[derive(Default)]
pub(crate) struct ScratchMedia {
    writer: Arc<AtomicBool>,
    files: Mutex<BTreeMap<String, File>>,
    counters: Arc<MediaCounters>,
}

impl ScratchMedia {
    fn create(op: MediaOp) -> Result<File, Error> {
        // A missing temporary directory is a storage failure. Never report
        // the requested Store artifact as absent during creation.
        tempfile::tempfile().map_err(|error| {
            let e = if error.kind() == io::ErrorKind::NotFound {
                io::Error::other(error)
            } else {
                error
            };
            Error::io(op, "recovery scratch", &e)
        })
    }

    // Serialize seeks on Windows, including simultaneous inspection readers.
    fn file<T>(
        &self,
        name: &str,
        op: MediaOp,
        run: impl FnOnce(&File) -> io::Result<T>,
    ) -> Result<T, Error> {
        let mut files = self.files.lock().map_err(|_| Error::Poisoned)?;
        if !files.contains_key(name) && matches!(op, MediaOp::Write | MediaOp::Append) {
            files.insert(name.to_owned(), Self::create(op)?);
        }
        let file = files.get(name).ok_or_else(|| Error::NotFound {
            name: name.to_owned(),
        })?;
        run(file).map_err(|e| Error::io(op, name, &e))
    }
}

impl Media for ScratchMedia {
    fn lock(&self) -> Result<WriterLease, Error> {
        WriterLease::acquire(&self.writer)
    }
    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        let mut bytes = vec![0; len];
        self.file(name, MediaOp::Read, |f| {
            read_exact_at(f, &mut bytes, offset)
        })?;
        self.counters.read(len);
        Ok(bytes)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.file(name, MediaOp::Write, |f| write_all_at(f, bytes, offset))?;
        self.counters.write(bytes.len());
        Ok(())
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        let offset = self.file(name, MediaOp::Append, |f| {
            let offset = f.metadata()?.len();
            write_all_at(f, bytes, offset)?;
            Ok(offset)
        })?;
        self.counters.write(bytes.len());
        Ok(offset)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        let achieved = self.file(name, MediaOp::Sync, |f| flush_file(f, strength))?;
        self.counters.sync(strength);
        Ok(achieved)
    }
    fn sync_namespace(&self, _dir: &str) -> Result<(), Error> {
        // Only the private map names these files. No directory entries to publish.
        self.counters.namespace_sync();
        Ok(())
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        let fail = |e| Error::io(MediaOp::AtomicReplace, name, &e);
        let file = Self::create(MediaOp::AtomicReplace)?;
        write_all_at(&file, bytes, 0).map_err(fail)?;
        flush_file(&file, SyncStrength::Full).map_err(fail)?;
        self.files
            .lock()
            .map_err(|_| Error::Poisoned)?
            .insert(name.to_owned(), file);
        self.counters.atomic_replace(bytes.len());
        Ok(())
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.file(name, MediaOp::Truncate, |f| f.set_len(len))?;
        self.counters.truncation();
        Ok(())
    }
    fn remove(&self, name: &str) -> Result<(), Error> {
        self.files.lock().map_err(|_| Error::Poisoned)?.remove(name);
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
        for name in self.files.lock().map_err(|_| Error::Poisoned)?.keys() {
            if let Some(rest) = name.strip_prefix(&prefix) {
                names.insert(rest.split('/').next().unwrap_or(rest).to_owned());
            }
        }
        Ok(names.into_iter().collect())
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.files
            .lock()
            .map_err(|_| Error::Poisoned)?
            .get(name)
            .map(|f| {
                f.metadata()
                    .map(|m| m.len())
                    .map_err(|e| Error::io(MediaOp::Stat, name, &e))
            })
            .transpose()
    }
    fn observer(&self) -> MediaCounterObserver {
        MediaCounterObserver::new(self.counters.clone())
    }
}
