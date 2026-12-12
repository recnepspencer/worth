//! The physical storage engine, through its public API.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::as_conversions,
    clippy::let_underscore_must_use,
    reason = "tests fail loudly on an unexpected refusal, index fixtures they built, \
              and discard commit receipts whose content the scenario does not inspect"
)]
mod suite {
    mod acknowledged_wal;
    mod blob_compaction_crashes;
    mod blob_disk;
    mod blob_lease_log_bounds;
    mod blob_recovery_index;
    mod blob_segment_compaction;
    mod blob_staging;
    mod blob_store;
    mod blob_upload_crashes;
    mod blob_upload_scaling;
    mod checkpoint_publication;
    mod checksums;
    mod cold_paging;
    mod crash_recovery;
    mod durability_tiers;
    mod formal_vectors;
    mod frame_cache;
    mod fs_media;
    mod group_commit;
    mod media_failure_fusing;
    mod quint_traces;
    mod ram_media;
    mod recovery_oracle;
    mod recursive_recovery;
    mod refusal_specs;
    mod writer_ownership;
}

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Mutex};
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

/// When a [`ScriptedMedia`] hook runs: before a mutation lands (an error
/// then fails it with nothing landed) or after.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Landing {
    Before,
    After,
}

type MutationHook = Box<dyn Fn(MediaOp, &str, Landing, &[u8]) -> Result<(), Error> + Send + Sync>;

/// Where a [`ScriptedMedia`] stops: at its `n`-th operation of any kind,
/// at its `n`-th operation of one kind, or at its `n`-th operation of one
/// kind on a name the matcher accepts.
#[derive(Clone, Copy)]
enum Stop {
    Step(u64),
    Op(MediaOp, u64),
    Named(MediaOp, fn(&str) -> bool, u64),
}

/// Wraps a media and scripts how it misbehaves: it stops at one operation
/// as a crash would (nothing after it happens, earlier writes stay wherever
/// the media put them), optionally landing only a prefix of that
/// operation's bytes, or fails just that operation with an I/O error; it slows syncs down; it reports syncs as only ordered
/// while a flag is set; and it runs a hook around every mutation (write,
/// append, atomic replace, remove).
pub struct ScriptedMedia<M> {
    inner: M,
    stop: Option<Stop>,
    torn_keep: Option<usize>,
    /// The stop fails only its own operation, as an I/O error would.
    fail_once: bool,
    /// Barriers the failing operation meets once it is under way and
    /// again before it returns.
    fail_gate: Option<(Arc<Barrier>, Arc<Barrier>)>,
    sync_delay: Duration,
    weak_syncs: Arc<AtomicBool>,
    hook: Option<MutationHook>,
    steps: AtomicU64,
    matching: AtomicU64,
    stopped: Mutex<bool>,
}

impl<M: Media> ScriptedMedia<M> {
    pub fn new(inner: M) -> Self {
        Self {
            inner,
            stop: None,
            torn_keep: None,
            fail_once: false,
            fail_gate: None,
            sync_delay: Duration::ZERO,
            weak_syncs: Arc::default(),
            hook: None,
            steps: AtomicU64::new(0),
            matching: AtomicU64::new(0),
            stopped: Mutex::new(false),
        }
    }

    /// Stops at the `step`-th operation; a write or append there lands only
    /// its first `torn_keep` bytes.
    pub fn stopping_at(mut self, step: u64, torn_keep: Option<usize>) -> Self {
        self.stop = Some(Stop::Step(step));
        self.torn_keep = torn_keep;
        self
    }

    /// Stops at the `nth` operation of kind `op` (as [`Self::stopping_at`]).
    pub fn stopping_at_op(mut self, op: MediaOp, nth: u64, torn_keep: Option<usize>) -> Self {
        self.stop = Some(Stop::Op(op, nth));
        self.torn_keep = torn_keep;
        self
    }

    /// Stops at the `nth` operation of kind `op` on a name `matches`
    /// accepts (as [`Self::stopping_at`]).
    pub fn stopping_at_named(
        mut self,
        op: MediaOp,
        matches: fn(&str) -> bool,
        nth: u64,
        torn_keep: Option<usize>,
    ) -> Self {
        self.stop = Some(Stop::Named(op, matches, nth));
        self.torn_keep = torn_keep;
        self
    }

    /// Fails only the `nth` operation of kind `op` on a name `matches`
    /// accepts, with an I/O error that changes nothing; later operations
    /// run as usual.
    pub fn failing_once_at_named(
        mut self,
        op: MediaOp,
        matches: fn(&str) -> bool,
        nth: u64,
    ) -> Self {
        self.stop = Some(Stop::Named(op, matches, nth));
        self.fail_once = true;
        self
    }

    /// Holds the failing operation of [`Self::failing_once_at_named`]
    /// until the test meets `entered` and then `release`.
    pub fn holding_the_failure(mut self, entered: Arc<Barrier>, release: Arc<Barrier>) -> Self {
        self.fail_gate = Some((entered, release));
        self
    }

    pub fn with_sync_delay(mut self, delay: Duration) -> Self {
        self.sync_delay = delay;
        self
    }

    /// While `weak` is set, every sync reports only [`AchievedDurability::Ordered`].
    pub fn weakening_syncs(mut self, weak: Arc<AtomicBool>) -> Self {
        self.weak_syncs = weak;
        self
    }

    pub fn with_hook(
        mut self,
        hook: impl Fn(MediaOp, &str, Landing) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Self {
        self.hook = Some(Box::new(move |op, name, at, _| hook(op, name, at)));
        self
    }

    fn with_payload_hook(mut self, hook: MutationHook) -> Self {
        self.hook = Some(hook);
        self
    }

    /// Runs `mutate` between the hook's `Before` and `After` calls.
    fn hooked<T>(
        &self,
        op: MediaOp,
        name: &str,
        bytes: &[u8],
        mutate: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        if let Some(hook) = &self.hook {
            hook(op, name, Landing::Before, bytes)?;
        }
        let done = mutate()?;
        if let Some(hook) = &self.hook {
            hook(op, name, Landing::After, bytes)?;
        }
        Ok(done)
    }

    pub fn stopped(&self) -> bool {
        *self.stopped.lock().unwrap()
    }

    /// `Ok(None)`: run the operation; `Ok(Some(keep))`: land `keep` bytes, then stop.
    fn step(&self, op: MediaOp, name: &str) -> Result<Option<usize>, Error> {
        let mut stopped = self.stopped.lock().unwrap();
        if *stopped {
            return Err(Error::Crashed);
        }
        let step = self.steps.fetch_add(1, Ordering::SeqCst) + 1;
        let stop = match self.stop {
            Some(Stop::Step(at)) => step == at,
            Some(Stop::Op(kind, nth)) if kind == op => {
                self.matching.fetch_add(1, Ordering::SeqCst) + 1 == nth
            }
            Some(Stop::Named(kind, matches, nth)) if kind == op && matches(name) => {
                self.matching.fetch_add(1, Ordering::SeqCst) + 1 == nth
            }
            _ => false,
        };
        if stop && self.fail_once {
            drop(stopped);
            if let Some((entered, release)) = &self.fail_gate {
                entered.wait();
                release.wait();
            }
            return Err(Error::Media {
                op,
                name: name.to_owned(),
                kind: std::io::ErrorKind::Other,
                detail: "scripted I/O failure".to_owned(),
            });
        }
        if stop {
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

    fn plain(&self, op: MediaOp, name: &str) -> Result<(), Error> {
        match self.step(op, name)? {
            None => Ok(()),
            Some(_) => Err(Error::Crashed),
        }
    }
}

impl<M: Media> Media for ScriptedMedia<M> {
    fn lock(&self) -> Result<worth_store::WriterLease, Error> {
        self.plain(MediaOp::Lock, "")?;
        self.inner.lock()
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.plain(MediaOp::Read, name)?;
        self.inner.read_range(name, offset, len)
    }

    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        let torn = self.step(MediaOp::Write, name)?;
        self.hooked(MediaOp::Write, name, bytes, || {
            self.landed(torn, bytes, |bytes| {
                self.inner.write_at(name, offset, bytes)
            })
        })
    }

    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        let torn = self.step(MediaOp::Append, name)?;
        let mut at = 0;
        self.hooked(MediaOp::Append, name, bytes, || {
            self.landed(torn, bytes, |bytes| {
                self.inner.append(name, bytes).map(|offset| at = offset)
            })
        })?;
        Ok(at)
    }

    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.plain(MediaOp::Sync, name)?;
        std::thread::sleep(self.sync_delay);
        let achieved = self.inner.sync(name, strength)?;
        Ok(if self.weak_syncs.load(Ordering::SeqCst) {
            AchievedDurability::Ordered
        } else {
            achieved
        })
    }

    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.plain(MediaOp::SyncNamespace, dir)?;
        self.inner.sync_namespace(dir)
    }

    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.plain(MediaOp::AtomicReplace, name)?;
        self.hooked(MediaOp::AtomicReplace, name, bytes, || {
            self.inner.atomic_replace(name, bytes)
        })
    }

    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.plain(MediaOp::Truncate, name)?;
        self.inner.truncate(name, len)
    }

    fn remove(&self, name: &str) -> Result<(), Error> {
        self.plain(MediaOp::Remove, name)?;
        self.hooked(MediaOp::Remove, name, &[], || self.inner.remove(name))
    }

    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.plain(MediaOp::List, dir)?;
        self.inner.list(dir)
    }

    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.plain(MediaOp::Stat, name)?;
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
