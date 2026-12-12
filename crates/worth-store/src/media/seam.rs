//! The `Media` seam: the only way storage bytes reach a device.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::{Error, MediaCounterObserver};

/// Exclusive use of an already locked device handle by one open. Wrappers
/// forward the inner lease so sharing the same handle cannot bypass it.
#[must_use = "dropping the lease releases the handle for another open"]
pub struct WriterLease(Arc<AtomicBool>);

impl WriterLease {
    pub(super) fn acquire(active: &Arc<AtomicBool>) -> Result<Self, Error> {
        active
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| Error::WriterLocked)?;
        Ok(Self(active.clone()))
    }
}

impl Drop for WriterLease {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// How strongly a sync flushes written bytes toward the device.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SyncStrength {
    /// A write-ordering barrier: earlier writes reach the device before later
    /// ones. Power-loss durable only where the platform has no cheaper barrier.
    Barrier,
    /// A power-loss durable flush (`F_FULLFSYNC` on macOS).
    Full,
}

/// What a completed sync actually guarantees, as the media reports it.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum AchievedDurability {
    /// Ordered against later writes, but a power loss may still drop it.
    Ordered,
    /// Survives power loss.
    PowerLoss,
}

pub(crate) type RangeReader<'a> = Box<dyn FnMut(u64, usize) -> Result<Vec<u8>, Error> + 'a>;

/// A device that stores named byte artifacts under one root.
///
/// Names are relative paths of lowercase segments (`wal/0000000000000001.wal`);
/// a parent directory comes into being with its first artifact. Plain writes
/// are volatile until [`Media::sync`] of the artifact, and a newly created
/// name is volatile until [`Media::sync_namespace`] of its directory.
/// [`Media::atomic_replace`], [`Media::truncate`] and [`Media::remove`] are
/// durable when they return. Every operation is counted by the media itself,
/// so a [`MediaCounterObserver`] sees every read and sync a store performs.
pub trait Media: Send + Sync {
    /// Locks the device for this handle's lifetime and leases the handle
    /// to one writer. A competing handle or lease returns [`Error::WriterLocked`].
    /// Wrappers must return the underlying device's lease.
    fn lock(&self) -> Result<WriterLease, Error>;

    /// `len` bytes at `offset`; refuses a range past the end.
    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error>;

    /// Read multiple extents of one immutable artifact. The caller holds
    /// its lifetime against replacement. Wrappers retain their regular
    /// read checks and fault injection unless they specialize this method.
    fn range_reader<'a>(&'a self, name: &'a str) -> Result<RangeReader<'a>, Error> {
        Ok(Box::new(move |offset, len| {
            self.read_range(name, offset, len)
        }))
    }

    /// Writes `bytes` at `offset`, creating the artifact and zero-filling any gap.
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error>;

    /// Appends `bytes`, creating the artifact; returns the offset written at.
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error>;

    /// Flushes the artifact's bytes and reports what the flush guarantees.
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error>;

    /// Makes every name created or removed in `dir` durable.
    fn sync_namespace(&self, dir: &str) -> Result<(), Error>;

    /// Durably replaces the artifact with `bytes`: a reader after any crash
    /// sees either the old bytes or the new ones.
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error>;

    /// Durably cuts the artifact to `len` bytes.
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error>;

    /// Durably deletes the artifact; deleting a missing artifact succeeds.
    fn remove(&self, name: &str) -> Result<(), Error>;

    /// The artifacts directly inside `dir`, sorted; empty when `dir` is missing.
    fn list(&self, dir: &str) -> Result<Vec<String>, Error>;

    /// The artifact's length, or `None` when it does not exist.
    fn stat(&self, name: &str) -> Result<Option<u64>, Error>;

    /// A live view of this media's operation counters.
    fn observer(&self) -> MediaCounterObserver;
}

/// Reads a whole artifact.
pub(crate) fn read_all(media: &dyn Media, name: &str) -> Result<Vec<u8>, Error> {
    let len = media.stat(name)?.ok_or_else(|| Error::NotFound {
        name: name.to_owned(),
    })?;
    let len = usize::try_from(len).map_err(|_| Error::TooLarge {
        bytes: len,
        limit: worth_id::usize_to_u64(usize::MAX),
    })?;
    media.read_range(name, 0, len)
}

/// A full sync that refuses to report less than power-loss durability:
/// whatever it covers is about to be reported durable.
pub(crate) fn sync_full(media: &dyn Media, name: &str) -> Result<(), Error> {
    match media.sync(name, SyncStrength::Full)? {
        AchievedDurability::PowerLoss => Ok(()),
        AchievedDurability::Ordered => Err(Error::FullSyncUnavailable {
            name: name.to_owned(),
        }),
    }
}

/// Refuses names that could leave the media root: absolute paths, `.` and
/// `..` segments, empty segments and anything outside `[a-z0-9._-]`.
pub(crate) fn validate_name(name: &str) -> Result<(), Error> {
    let refuse = |reason| {
        Err(Error::InvalidName {
            name: name.to_owned(),
            reason,
        })
    };
    if name.is_empty() || name.len() > 255 {
        return refuse("names are 1 to 255 bytes");
    }
    for segment in name.split('/') {
        if segment.is_empty() {
            return refuse("empty segment or absolute path");
        }
        if segment == "." || segment == ".." {
            return refuse("`.` and `..` segments are refused");
        }
        let legal =
            |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-');
        if !segment.chars().all(legal) {
            return refuse("only lowercase ASCII letters, digits, `.`, `_` and `-` are allowed");
        }
    }
    Ok(())
}

/// The directory part of a name (`""` for the root).
pub(crate) fn parent_of(name: &str) -> &str {
    name.rfind('/').map_or("", |at| &name[..at])
}
