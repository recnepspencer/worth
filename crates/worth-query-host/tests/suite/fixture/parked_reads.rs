//! Media whose chosen reads wait, so a test can act in the middle of one.

use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Mutex;
use std::time::Duration;

use worth_query_host::{RamDisk, RamMedia};
use worth_store::{
    AchievedDurability, Error, Media, MediaCounterObserver, SyncStrength, WriterLease,
};

const PATIENCE: Duration = Duration::from_secs(30);

/// A disk on which every read `parks` picks waits to be resumed.
pub struct ParkedReads<F> {
    disk: RamMedia,
    parks: F,
    parked: SyncSender<()>,
    resume: Mutex<Receiver<()>>,
}

/// The test's end of a [`ParkedReads`].
pub struct Parked {
    arrived: Receiver<()>,
    release: SyncSender<()>,
}

impl Parked {
    /// Waits until a read is parked.
    pub fn arrived(&self) {
        self.arrived.recv_timeout(PATIENCE).unwrap();
    }

    pub fn resume(&self) {
        self.release.send(()).unwrap();
    }
}

impl<F: Fn(&str, u64) -> bool + Send + Sync> ParkedReads<F> {
    pub fn of(disk: &RamDisk, parks: F) -> (Self, Parked) {
        let (parked, arrived) = sync_channel(1);
        let (release, resume) = sync_channel(1);
        let media = Self {
            disk: RamMedia::new(disk),
            parks,
            parked,
            resume: Mutex::new(resume),
        };
        (media, Parked { arrived, release })
    }
}

impl<F: Fn(&str, u64) -> bool + Send + Sync> Media for ParkedReads<F> {
    fn exclude_readers(&self, name: &str) -> Result<Option<worth_store::ReaderExclusion>, Error> {
        self.disk.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        if (self.parks)(name, offset) {
            self.parked.send(()).unwrap();
            let resume = self.resume.lock().unwrap();
            resume.recv_timeout(PATIENCE).unwrap();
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
