//! The open handle of the artifact most recently appended through one media
//! owner, kept so sequential appends and file synchronizations of the active
//! WAL segment skip reopening its directory and file and re-deriving its
//! mutation sequence.
//!
//! The handle is valid only while no other mutation has been admitted through
//! the owner: every admitted mutation other than an append or synchronization
//! (create, delete, rename, replace, truncate, write, directory sync), lost
//! ownership, and owner close invalidate it first, closing the file before that
//! mutation reaches the filesystem. A failed or indeterminate append or
//! synchronization closes it too. While a fault schedule is installed nothing
//! is cached, so fault courts see the exact open-per-operation sequence.
//! The lifecycle is modeled and proved in `specs/lean/wal_append_handle`.
use std::sync::{Mutex, MutexGuard};

use super::super::file_mutation_sequence::FileMutationSequence;

#[derive(Debug, Default)]
pub(in crate::filesystem_media) struct ArtifactAppendHandleCache {
    slot: Mutex<AppendHandleSlot>,
}

/// `epoch` advances on every invalidation, so a handle taken out for one
/// operation returns only when no invalidation happened while it was out.
/// `sealed` permanently disables caching once mutation ownership is lost.
#[derive(Debug, Default)]
struct AppendHandleSlot {
    epoch: u64,
    sealed: bool,
    cached: Option<CachedArtifactAppend>,
}

/// One open read-write artifact file and its owner-local mutation sequence.
#[derive(Debug)]
pub(in crate::filesystem_media) struct CachedArtifactAppend {
    key: String,
    pub(in crate::filesystem_media) file: cap_std::fs::File,
    pub(in crate::filesystem_media) sequence: FileMutationSequence,
}

/// Permission to return a handle: the epoch observed when it was taken.
#[must_use]
pub(in crate::filesystem_media) struct AppendHandleLease {
    epoch: u64,
}

impl CachedArtifactAppend {
    pub(in crate::filesystem_media) fn new(
        key: String,
        file: cap_std::fs::File,
        sequence: FileMutationSequence,
    ) -> Self {
        Self {
            key,
            file,
            sequence,
        }
    }
}

impl ArtifactAppendHandleCache {
    /// Takes the cached handle when it opens exactly `key`; a handle for any
    /// other artifact is closed outside the lock. The lease returns a handle
    /// via `restore`.
    pub(in crate::filesystem_media) fn take(
        &self,
        key: &str,
    ) -> (AppendHandleLease, Option<CachedArtifactAppend>) {
        let mut slot = self.slot();
        let (epoch, sealed, taken) = (slot.epoch, slot.sealed, slot.cached.take());
        drop(slot);
        let cached = if sealed {
            drop(taken);
            None
        } else {
            taken.filter(|cached| cached.key == key)
        };
        (AppendHandleLease { epoch }, cached)
    }

    /// Keeps `handle` open for the next append unless an invalidation or seal
    /// happened since `lease` was issued, in which case it closes here.
    pub(in crate::filesystem_media) fn restore(
        &self,
        lease: AppendHandleLease,
        handle: CachedArtifactAppend,
    ) {
        let mut slot = self.slot();
        let closed = if !slot.sealed && slot.epoch == lease.epoch {
            slot.cached.replace(handle)
        } else {
            Some(handle)
        };
        drop(slot);
        drop(closed);
    }

    /// Closes the cached handle before an admitted mutation takes effect.
    pub(in crate::filesystem_media) fn invalidate(&self) {
        let mut slot = self.slot();
        slot.epoch = slot.epoch.wrapping_add(1);
        let closed = slot.cached.take();
        drop(slot);
        drop(closed);
    }

    /// Permanently disables caching and closes any cached handle after
    /// mutation ownership is lost so no in-flight append can repopulate it.
    pub(in crate::filesystem_media) fn seal(&self) {
        let mut slot = self.slot();
        slot.sealed = true;
        slot.epoch = slot.epoch.wrapping_add(1);
        let closed = slot.cached.take();
        drop(slot);
        drop(closed);
    }

    #[cfg(test)]
    pub(in crate::filesystem_media) fn cached_key(&self) -> Option<String> {
        self.slot().cached.as_ref().map(|cached| cached.key.clone())
    }

    fn slot(&self) -> MutexGuard<'_, AppendHandleSlot> {
        self.slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
