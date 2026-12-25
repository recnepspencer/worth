//! Media that log what a home asks of them, in order, so a dry run finds
//! the operation a fault plan must name to cut a commit at one boundary.

use std::sync::{Arc, Mutex};

use worth_store::{
    AchievedDurability, Error, Media, MediaCounterObserver, MediaOp, RamMedia, SyncStrength,
    WriterLease,
};

/// One operation: its kind, the file it touched and how many bytes it
/// carried.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Logged {
    pub op: MediaOp,
    pub name: String,
    pub len: usize,
}

#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<Logged>>>);

impl Log {
    pub fn len(&self) -> usize {
        self.0
            .lock()
            .expect("the recorder lock is not poisoned")
            .len()
    }

    pub fn entries(&self) -> Vec<Logged> {
        self.0
            .lock()
            .expect("the recorder lock is not poisoned")
            .clone()
    }

    fn push(&self, op: MediaOp, name: &str, len: usize) {
        let name = name.to_owned();
        self.0
            .lock()
            .expect("the recorder lock is not poisoned")
            .push(Logged { op, name, len });
    }
}

/// [`RamMedia`] counted as a fault plan counts it.
pub struct Recorder {
    pub inner: RamMedia,
    pub log: Log,
}

impl Media for Recorder {
    fn lock(&self) -> Result<WriterLease, Error> {
        self.log.push(MediaOp::Lock, "", 0);
        self.inner.lock()
    }
    fn exclude_readers(&self, name: &str) -> Result<Option<worth_store::ReaderExclusion>, Error> {
        self.inner.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.log.push(MediaOp::Read, name, len);
        self.inner.read_range(name, offset, len)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.log.push(MediaOp::Write, name, bytes.len());
        self.inner.write_at(name, offset, bytes)
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.log.push(MediaOp::Append, name, bytes.len());
        self.inner.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.log.push(MediaOp::Sync, name, 0);
        self.inner.sync(name, strength)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.log.push(MediaOp::SyncNamespace, dir, 0);
        self.inner.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.log.push(MediaOp::AtomicReplace, name, bytes.len());
        self.inner.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.log.push(MediaOp::Truncate, name, 0);
        self.inner.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), Error> {
        self.log.push(MediaOp::Remove, name, 0);
        self.inner.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.log.push(MediaOp::List, dir, 0);
        self.inner.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.log.push(MediaOp::Stat, name, 0);
        self.inner.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}
