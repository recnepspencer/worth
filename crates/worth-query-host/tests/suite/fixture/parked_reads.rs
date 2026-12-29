//! Media whose chosen reads wait, so a test can act in the middle of one, or
//! whose page reads fail while a test says so.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use worth_query_host::{RamDisk, RamMedia};
use worth_store::{
    AchievedDurability, Error, Media, MediaCounterObserver, MediaOp, SyncStrength, WriterLease,
};

const PATIENCE: Duration = Duration::from_secs(30);

/// A disk on which every read `parks` picks waits to be resumed.
pub struct ParkedReads<F> {
    disk: RamMedia,
    parks: F,
    page_write: Arc<AtomicBool>,
    parked: SyncSender<()>,
    resume: Mutex<Receiver<()>>,
    failing: FailingReads,
}

/// The test's end of a [`ParkedReads`].
pub struct Parked {
    arrived: Receiver<()>,
    page_write: Arc<AtomicBool>,
    release: SyncSender<()>,
}

impl Parked {
    /// Pause a checkpoint during its flush, outside the Home writer.
    pub fn park_next_page_write(&self) {
        self.page_write.store(true, Ordering::SeqCst);
    }

    /// Waits until an operation is parked.
    pub fn arrived(&self) {
        self.arrived.recv_timeout(PATIENCE).unwrap();
    }

    pub fn resume(&self) {
        self.release.send(()).unwrap();
    }
}

/// Fails the page reads of its disk for as long as one closure runs.
#[derive(Clone, Default)]
pub struct FailingReads {
    armed: Arc<AtomicBool>,
    refused: Arc<AtomicU64>,
}

impl FailingReads {
    /// A disk no read of which waits, and what makes its page reads fail.
    pub fn of(disk: &RamDisk) -> (ParkedReads<fn(&str, u64) -> bool>, Self) {
        let (mut media, _) = ParkedReads::of(disk, (|_, _| false) as fn(&str, u64) -> bool);
        let failing = Self::default();
        media.failing = failing.clone();
        (media, failing)
    }

    pub fn during<T>(&self, run: impl FnOnce() -> T) -> T {
        self.armed.store(true, Ordering::SeqCst);
        let answer = run();
        self.armed.store(false, Ordering::SeqCst);
        answer
    }

    /// How many reads failed so far.
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::SeqCst)
    }

    fn check(&self, name: &str) -> Result<(), Error> {
        if !self.armed.load(Ordering::SeqCst) || !name.starts_with("pages/") {
            return Ok(());
        }
        self.refused.fetch_add(1, Ordering::SeqCst);
        Err(Error::Media {
            op: MediaOp::Read,
            name: name.to_owned(),
            kind: std::io::ErrorKind::Other,
            detail: "the test failed this read".to_owned(),
        })
    }
}

impl<F: Fn(&str, u64) -> bool + Send + Sync> ParkedReads<F> {
    pub fn of(disk: &RamDisk, parks: F) -> (Self, Parked) {
        let (parked, arrived) = sync_channel(1);
        let (release, resume) = sync_channel(1);
        let page_write = Arc::new(AtomicBool::new(false));
        let media = Self {
            page_write: page_write.clone(),
            disk: RamMedia::new(disk),
            parks,
            parked,
            resume: Mutex::new(resume),
            failing: FailingReads::default(),
        };
        (
            media,
            Parked {
                arrived,
                release,
                page_write,
            },
        )
    }

    fn park(&self) {
        self.parked.send(()).unwrap();
        self.resume.lock().unwrap().recv_timeout(PATIENCE).unwrap();
    }
}

impl<F: Fn(&str, u64) -> bool + Send + Sync> Media for ParkedReads<F> {
    fn exclude_readers(&self, name: &str) -> Result<Option<worth_store::ReaderExclusion>, Error> {
        self.disk.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.failing.check(name)?;
        if (self.parks)(name, offset) {
            self.park();
        }
        self.disk.read_range(name, offset, len)
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.disk.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.disk.sync(name, strength)
    }
    fn lock(&self) -> Result<WriterLease, Error> {
        self.disk.lock()
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        if name.starts_with("pages/") && self.page_write.swap(false, Ordering::SeqCst) {
            self.park();
        }
        self.disk.write_at(name, offset, bytes)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.disk.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.disk.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.disk.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), Error> {
        self.disk.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.disk.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.disk.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.disk.observer()
    }
}
