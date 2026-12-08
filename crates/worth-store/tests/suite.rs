//! The physical storage engine, through its public API.
mod suite {
    mod blob_staging;
    mod blob_store;
    mod checkpoint_publication;
    mod checksums;
    mod cold_paging;
    mod crash_recovery;
    mod durability_tiers;
    mod formal_vectors;
    mod frame_cache;
    mod fs_media;
    mod group_commit;
    mod ram_media;
    mod recovery_oracle;
}

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use worth_id::HomeId;
use worth_store::{
    AchievedDurability, Error, Media, MediaCounterObserver, MediaOp, RamDisk, RamMedia, Recovery,
    Store, StoreConfig, SyncStrength,
};

pub fn home(tag: u8) -> HomeId {
    HomeId::from_bytes([tag; 16])
}

pub fn config(tag: u8) -> StoreConfig {
    StoreConfig::new(home(tag))
}

pub fn open_ram(disk: &RamDisk, config: StoreConfig) -> (Store, Recovery) {
    Store::open(RamMedia::new(disk), config).expect("a RamDisk store opens")
}

/// A small deterministic generator, so seeded tests need no seed plumbing.
pub struct Seed(pub u64);

impl Seed {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }

    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.below(256) as u8).collect()
    }
}

/// A fresh directory under the target's scratch space.
pub fn scratch_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("worth-store")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

/// Wraps a media to stop the process at one operation (as a crash would:
/// nothing after it happens, earlier writes stay wherever the media put
/// them), optionally landing only a prefix of that operation's bytes, and to
/// slow every sync down.
pub struct Interrupting<M> {
    inner: M,
    stop_at: Option<u64>,
    torn_keep: Option<usize>,
    sync_delay: Duration,
    steps: AtomicU64,
    stopped: Mutex<bool>,
}

impl<M: Media> Interrupting<M> {
    pub fn new(inner: M) -> Self {
        Self {
            inner,
            stop_at: None,
            torn_keep: None,
            sync_delay: Duration::ZERO,
            steps: AtomicU64::new(0),
            stopped: Mutex::new(false),
        }
    }

    /// Stops at the `step`-th operation; a write or append there lands only
    /// its first `torn_keep` bytes.
    pub fn stopping_at(mut self, step: u64, torn_keep: Option<usize>) -> Self {
        self.stop_at = Some(step);
        self.torn_keep = torn_keep;
        self
    }

    pub fn with_sync_delay(mut self, delay: Duration) -> Self {
        self.sync_delay = delay;
        self
    }

    pub fn stopped(&self) -> bool {
        *self.stopped.lock().unwrap()
    }

    /// `Ok(None)`: run the operation; `Ok(Some(keep))`: land `keep` bytes, then stop.
    fn step(&self) -> Result<Option<usize>, Error> {
        let mut stopped = self.stopped.lock().unwrap();
        if *stopped {
            return Err(Error::Crashed);
        }
        let step = self.steps.fetch_add(1, Ordering::SeqCst) + 1;
        if Some(step) == self.stop_at {
            *stopped = true;
            return match self.torn_keep {
                Some(keep) => Ok(Some(keep)),
                None => Err(Error::Crashed),
            };
        }
        Ok(None)
    }

    fn landed(
        &self,
        torn: Option<usize>,
        bytes: &[u8],
        land: impl FnOnce(&[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        match torn {
            None => land(bytes),
            Some(keep) => {
                land(&bytes[..keep.min(bytes.len())])?;
                Err(Error::Crashed)
            }
        }
    }

    fn plain(&self) -> Result<(), Error> {
        match self.step()? {
            None => Ok(()),
            Some(_) => Err(Error::Crashed),
        }
    }
}

impl<M: Media> Media for Interrupting<M> {
    fn lock(&self) -> Result<(), Error> {
        self.plain()?;
        self.inner.lock()
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.plain()?;
        self.inner.read_range(name, offset, len)
    }

    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        let torn = self.step()?;
        self.landed(torn, bytes, |bytes| {
            self.inner.write_at(name, offset, bytes)
        })
    }

    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        let torn = self.step()?;
        let mut at = 0;
        self.landed(torn, bytes, |bytes| {
            self.inner.append(name, bytes).map(|offset| at = offset)
        })?;
        Ok(at)
    }

    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.plain()?;
        std::thread::sleep(self.sync_delay);
        self.inner.sync(name, strength)
    }

    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.plain()?;
        self.inner.sync_namespace(dir)
    }

    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.plain()?;
        self.inner.atomic_replace(name, bytes)
    }

    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.plain()?;
        self.inner.truncate(name, len)
    }

    fn remove(&self, name: &str) -> Result<(), Error> {
        self.plain()?;
        self.inner.remove(name)
    }

    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.plain()?;
        self.inner.list(dir)
    }

    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.plain()?;
        self.inner.stat(name)
    }

    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}

/// The operation kinds a crash plan can name, for seeded choice.
pub const CRASH_OPS: [MediaOp; 6] = [
    MediaOp::Append,
    MediaOp::Sync,
    MediaOp::AtomicReplace,
    MediaOp::Write,
    MediaOp::Remove,
    MediaOp::Truncate,
];
