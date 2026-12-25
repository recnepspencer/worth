//! `FusedMedia`: the store's one handle onto its media, fused dead by the
//! first device failure.
//!
//! After a write or sync fails, the device may have dropped the written
//! pages (or directory entries) while marking them clean, so a later sync
//! can report success over bytes or names that are gone. Nothing on the
//! media may count as durable after such a failure: the first `Media` (or
//! `Crashed`) failure of a mutating operation (write, append, truncate,
//! sync, namespace sync, atomic replace, remove) fuses the handle, and
//! every later operation refuses ([`Error::Poisoned`], or
//! [`Error::Crashed`] when the media crashed) until the store reopens and
//! recovers from what the media really holds. A crash any operation
//! reports, a read included, fuses too. A full sync that reaches less than
//! power-loss durability fuses as well: every caller treats it as a
//! failure (`sync_full`). [`Error::NotFound`] (a name already deleted) is
//! an answer, not a device failure, and never fuses.
//!
//! Syncs of one name are serialized, so a sync waiting behind a failing
//! one sees the fuse instead of a misleading success. An atomic replace or
//! remove, which renames or unlinks and then syncs the parent directory,
//! is serialized with the namespace syncs of that directory the same way.
//! Other operations still run concurrently.
//!
//! The shared [`Health`] carries the fuse to the WAL and the blob store,
//! which refuse with it under their own locks; the WAL also fuses it on a
//! fault of its own (an internal fault refused part-way through a write).

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use worth_id::usize_to_u64;

use crate::media::seam::parent_of;
use crate::media::ReaderShare;
use crate::{AchievedDurability, Error, Media, MediaCounterObserver, SyncStrength};

const HEALTHY: u8 = 0;
const POISONED: u8 = 1;
const CRASHED: u8 = 2;

/// Lock stripes serializing syncs by name.
const STRIPES: usize = 32;

/// Whether the store's media has failed since it opened; shared by every
/// subsystem of one open store.
#[derive(Clone, Debug, Default)]
pub(crate) struct Health(Arc<AtomicU8>);

impl Health {
    /// Refuses once the media failed.
    pub(crate) fn check(&self) -> Result<(), Error> {
        match self.0.load(Ordering::Acquire) {
            HEALTHY => Ok(()),
            CRASHED => Err(Error::Crashed),
            _ => Err(Error::Poisoned),
        }
    }

    /// Records a failure. A crash outranks any other failure: reopening
    /// recovers either way, and a crash is what the caller reports.
    pub(crate) fn fuse(&self, cause: &Error) {
        let state = if matches!(cause, Error::Crashed) {
            CRASHED
        } else {
            POISONED
        };
        self.0.fetch_max(state, Ordering::AcqRel);
    }
}

/// Whether `error` reports a device failure (a missing name is
/// [`Error::NotFound`], an answer).
fn fuses(error: &Error) -> bool {
    matches!(error, Error::Media { .. } | Error::Crashed)
}

pub(crate) struct FusedMedia {
    inner: Arc<dyn Media>,
    // Every writable page and blob handle shares this open, even if it
    // outlives Store. Bare media Arcs and counter observers do not.
    writer: Option<crate::WriterLease>,
    /// The page index a snapshot shares with the directory's writer, for as
    /// long as a page or blob handle of this open can still read.
    _shared: Option<ReaderShare>,
    health: Health,
    syncs: [Mutex<()>; STRIPES],
}

impl FusedMedia {
    pub(crate) fn new(inner: Arc<dyn Media>) -> Result<Self, Error> {
        let writer = inner.lock()?;
        Ok(Self::assemble(inner, Some(writer), None))
    }

    pub(crate) fn snapshot(inner: Arc<crate::FsMedia>, shared: Option<ReaderShare>) -> Self {
        Self::assemble(inner, None, shared)
    }

    fn assemble(
        inner: Arc<dyn Media>,
        writer: Option<crate::WriterLease>,
        shared: Option<ReaderShare>,
    ) -> Self {
        Self {
            inner,
            writer,
            _shared: shared,
            health: Health::default(),
            syncs: std::array::from_fn(|_| Mutex::new(())),
        }
    }

    pub(crate) fn is_snapshot(&self) -> bool {
        self.writer.is_none()
    }

    pub(crate) fn require_writer(&self) -> Result<(), Error> {
        self.writer
            .as_ref()
            .map(|_| ())
            .ok_or(Error::InvalidConfig {
                reason: "read-only snapshot",
            })
    }

    pub(crate) fn health(&self) -> Health {
        self.health.clone()
    }

    /// Runs a mutating operation unless fused, fusing on its failure.
    fn mutate<T>(&self, op: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        self.health.check()?;
        self.require_writer()?;
        let done = op();
        if let Err(error) = &done
            && fuses(error)
        {
            self.health.fuse(error);
        }
        done
    }

    /// Runs a read unless fused, fusing if it reports a crash.
    fn observe<T>(&self, op: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        self.health.check()?;
        let done = op();
        if let Err(error @ Error::Crashed) = &done {
            self.health.fuse(error);
        }
        done
    }

    /// The stripe that serializes syncs of `name`.
    fn stripe(&self, name: &str) -> MutexGuard<'_, ()> {
        let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        let at = usize::try_from(hash % usize_to_u64(STRIPES)).unwrap_or(0);
        self.syncs
            .get(at)
            .unwrap_or(&self.syncs[0])
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Media for FusedMedia {
    fn lock(&self) -> Result<crate::WriterLease, Error> {
        Err(Error::WriterLocked)
    }

    fn exclude_readers(&self, name: &str) -> Result<Option<crate::ReaderExclusion>, Error> {
        self.observe(|| self.inner.exclude_readers(name))
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.observe(|| self.inner.read_range(name, offset, len))
    }

    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.mutate(|| self.inner.write_at(name, offset, bytes))
    }

    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.mutate(|| self.inner.append(name, bytes))
    }

    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        let _serial = self.stripe(name);
        let achieved = self.mutate(|| self.inner.sync(name, strength))?;
        // Every full sync the store asks for is about to report its bytes
        // durable (`sync_full`): one falling short fails like an error.
        if strength == SyncStrength::Full && achieved != AchievedDurability::PowerLoss {
            self.health.fuse(&Error::Poisoned);
        }
        Ok(achieved)
    }

    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        let _serial = self.stripe(dir);
        self.mutate(|| self.inner.sync_namespace(dir))
    }

    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        let _serial = self.stripe(parent_of(name));
        self.mutate(|| self.inner.atomic_replace(name, bytes))
    }

    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.mutate(|| self.inner.truncate(name, len))
    }

    fn remove(&self, name: &str) -> Result<(), Error> {
        let _serial = self.stripe(parent_of(name));
        self.mutate(|| self.inner.remove(name))
    }

    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.observe(|| self.inner.list(dir))
    }

    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.observe(|| self.inner.stat(name))
    }

    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}
