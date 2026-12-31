//! The one checkpoint.
//!
//! A checkpoint first persists the blob index of every segment whose
//! entries changed (one segment sync and one index file each), then seals
//! the WAL (every committed record durable, a fresh segment open), writes
//! back and syncs every page reachable from the new roots (and from pinned
//! roots), durably writes the page index, and then publishes all of it with one `atomic_replace` of the manifest. Only after
//! that publication does it delete WAL segments wholly at or below the
//! cutoff, admit retired page slots for reuse and release young blobs to
//! garbage collection. A crash before publication leaves the previous
//! checkpoint intact; one after it leaves at most stale files that the next
//! recovery removes.

use crate::enrollment::Enrollment;
use crate::manifest::{Manifest, MANIFEST_NAME};
use crate::{Error, Lsn, PageRef, Store};
use std::sync::{MutexGuard, PoisonError};

/// What a published checkpoint covered.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckpointReceipt {
    /// Records through this LSN need no replay.
    pub lsn: Lsn,
    pub generation: u64,
    pub retired_segments: usize,
    pub retired_pages: usize,
}

/// A provisional reservation covering the interval while the captured
/// root is flushing. Publication binds it in the same manifest edit.
pub struct ArchiveStart<'a> {
    store: &'a Store,
    enrollment: Enrollment,
    attempted: bool,
    _guard: MutexGuard<'a, ()>,
}

impl ArchiveStart<'_> {
    pub fn publish(mut self, roots: &[PageRef]) -> Result<CheckpointReceipt, Error> {
        self.publish_held(roots)
    }

    /// Attempt publication once, retaining the reservation until the
    /// caller has reacquired its writer, even on a failed flush.
    pub fn publish_held(&mut self, roots: &[PageRef]) -> Result<CheckpointReceipt, Error> {
        if std::mem::replace(&mut self.attempted, true) {
            return Err(Error::ArchiveState);
        }
        self.store.checkpoint_inner(
            roots,
            Lsn::new(self.enrollment.cut),
            Some(self.enrollment),
            false,
            false,
        )
    }
}

impl Drop for ArchiveStart<'_> {
    fn drop(&mut self) {
        if let Ok(manifest) = self.store.manifest.lock()
            && !manifest
                .archive
                .is_some_and(|a| a.generation == self.enrollment.generation)
        {
            self.store.wal.end_hold();
        }
    }
}

impl Store {
    pub(crate) fn reserve_start(
        &self,
        mut enrollment: Enrollment,
    ) -> Result<ArchiveStart<'_>, Error> {
        let guard = self
            .checkpoints
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let manifest = self.manifest.lock()?;
        if manifest
            .archive
            .is_some_and(|a| a.live() || a.archive == enrollment.archive)
            || enrollment.max_frames == 0
        {
            return Err(Error::ArchiveState);
        }
        enrollment.generation = manifest
            .checkpoint_generation
            .checked_add(1)
            .ok_or(Error::Exhausted)?;
        drop(manifest);
        self.wal.begin_hold(enrollment.cut, enrollment.cap)?;
        Ok(ArchiveStart {
            store: self,
            enrollment,
            attempted: false,
            _guard: guard,
        })
    }

    pub fn check_checkpoint(&self, through: Lsn) -> Result<(), Error> {
        Self::check_hold(&*self.manifest.lock()?, through)
    }

    /// Refuse a blocked replica seed before it allocates checkpoint pages.
    pub fn try_check_checkpoint(&self, through: Lsn) -> Result<(), Error> {
        Self::check_hold(&*self.checkpoint_manifest(true)?, through)
    }

    fn check_hold(manifest: &Manifest, through: Lsn) -> Result<(), Error> {
        if let Some(archive) = manifest.archive.filter(|a| a.live())
            && archive.ack.is_none_or(|ack| through.get() > ack.through())
        {
            return Err(Error::ArchiveBehind);
        }
        Ok(())
    }
    /// Publishes `roots` as the durable page state that reflects every
    /// record through `through`, and retires the WAL before it.
    ///
    /// Uses incremental copy-on-write 4 KiB index blocks (`O(changed_blocks)`).
    /// Call [`Store::reclaim_pages`] for explicit full reachability reclamation
    /// and index/slot compaction.
    pub fn checkpoint(&self, roots: &[PageRef], through: Lsn) -> Result<CheckpointReceipt, Error> {
        // Serialize generation selection through retirement, but let durable
        // receipts publish while we prepare the checkpoint and clean up.
        let _checkpoint = self
            .checkpoints
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.checkpoint_inner(roots, through, None, false, false)
    }

    /// Explicit maintenance pass: runs full reachability reclamation over the
    /// page table, retires unreachable slots, compacts the CoW index arena,
    /// truncates `pages/slots.dat`, and publishes `roots` through `through`.
    pub fn reclaim_pages(
        &self,
        roots: &[PageRef],
        through: Lsn,
    ) -> Result<CheckpointReceipt, Error> {
        let _checkpoint = self
            .checkpoints
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.checkpoint_inner(roots, through, None, false, true)
    }

    /// Replica seed polls must yield to an in-flight checkpoint or strict
    /// receipt, including a replacement that starts during page flush.
    pub fn try_checkpoint(
        &self,
        roots: &[PageRef],
        through: Lsn,
    ) -> Result<CheckpointReceipt, Error> {
        let _checkpoint = match self.checkpoints.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::WouldBlock) => return Err(Error::OutsideCoverage),
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        };
        self.checkpoint_inner(roots, through, None, true, false)
    }

    fn checkpoint_manifest(&self, poll: bool) -> Result<MutexGuard<'_, Manifest>, Error> {
        if poll {
            self.manifest.try_snapshot()?.ok_or(Error::OutsideCoverage)
        } else {
            self.manifest.lock()
        }
    }

    fn checkpoint_inner(
        &self,
        roots: &[PageRef],
        through: Lsn,
        start: Option<Enrollment>,
        poll: bool,
        reclaim: bool,
    ) -> Result<CheckpointReceipt, Error> {
        // A checkpoint publishes this open's manifest: its epoch first.
        self.reserve_epoch()?;
        let manifest = self.checkpoint_manifest(poll)?;
        Self::check_hold(&manifest, through)?;
        let last = self.wal.last_lsn();
        if through.get() > last {
            return Err(Error::CheckpointAhead {
                through: through.get(),
                last,
            });
        }
        if through.get() < manifest.checkpoint_lsn {
            return Err(Error::CheckpointBehind {
                through: through.get(),
                checkpointed: manifest.checkpoint_lsn,
            });
        }
        let generation = manifest
            .checkpoint_generation
            .checked_add(1)
            .ok_or(Error::Exhausted)?;
        drop(manifest);
        self.blobs.persist_index()?;
        let sealed = self.wal.seal()?;
        let pages = if reclaim {
            self.pages.reclaim(roots, generation)?
        } else {
            self.pages.checkpoint(roots, generation)?
        };
        let retired_pages = pages.retired;
        let (retired, wal_first_segment) = self.wal.retirement(through.get());
        let previous_index = match self.publish_checkpoint(
            roots,
            through,
            generation,
            sealed,
            wal_first_segment,
            start,
            poll,
        ) {
            Ok(index) => index,
            Err(error) => {
                self.pages.abandoned();
                return Err(error);
            }
        };
        // Published: apply every in-memory effect before any deletion can
        // fail. A file a failed deletion leaves behind is stale to the next
        // recovery, which removes it.
        self.wal.forget(&retired);
        self.blobs.checkpointed();
        let mut deleted = self.pages.published(previous_index, pages);
        for segment in &retired {
            deleted = deleted.and(self.media.remove(&segment.name()));
        }
        deleted?;
        Ok(CheckpointReceipt {
            lsn: through,
            generation,
            retired_segments: retired.len(),
            retired_pages,
        })
    }

    fn publish_checkpoint(
        &self,
        roots: &[PageRef],
        through: Lsn,
        generation: u64,
        sealed: u64,
        wal_first_segment: u64,
        start: Option<Enrollment>,
        poll: bool,
    ) -> Result<u64, Error> {
        // Recheck health and preserve every receipt published since sealing.
        let mut manifest = self.checkpoint_manifest(poll)?;
        let next = Manifest {
            archive: start.or(manifest.archive),
            durable_through: manifest.durable_through.max(sealed).max(through.get()),
            checkpoint_lsn: through.get(),
            checkpoint_generation: generation,
            wal_first_segment,
            page_index: generation,
            roots: roots.to_vec(),
            voter: None,
            ..manifest.clone()
        };
        self.media.atomic_replace(MANIFEST_NAME, &next.encode()?)?;
        Ok(std::mem::replace(&mut *manifest, next).page_index)
    }
}
