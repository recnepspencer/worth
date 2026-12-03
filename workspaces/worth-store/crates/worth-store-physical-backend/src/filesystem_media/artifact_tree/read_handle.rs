//! Bounded read-only artifact handle cache owned beside the append handle cache.
//!
//! Invalidated on every non-append mutation, lost ownership, and owner close
//! through `ArtifactAppendHandleCache`, and disabled whenever a fault schedule
//! is installed so fault courts observe exact open-per-operation sequences.
use std::sync::{Mutex, MutexGuard};

const MAX_CACHED_READ_HANDLES: usize = 8;

#[derive(Debug, Default)]
pub(in crate::filesystem_media) struct ArtifactReadHandleCache {
    slot: Mutex<ReadHandleSlot>,
}

#[derive(Debug, Default)]
struct ReadHandleSlot {
    epoch: u64,
    sealed: bool,
    entries: Vec<CachedArtifactRead>,
}

#[derive(Debug)]
pub(in crate::filesystem_media) struct CachedArtifactRead {
    key: String,
    pub(in crate::filesystem_media) file: cap_std::fs::File,
}

#[must_use]
pub(in crate::filesystem_media) struct ReadHandleLease {
    epoch: u64,
}

impl CachedArtifactRead {
    pub(in crate::filesystem_media) fn new(key: String, file: cap_std::fs::File) -> Self {
        Self { key, file }
    }
}

impl ArtifactReadHandleCache {
    pub(in crate::filesystem_media) fn take(
        &self,
        key: &str,
    ) -> (ReadHandleLease, Option<CachedArtifactRead>) {
        let mut slot = self.slot();
        let epoch = slot.epoch;
        if slot.sealed {
            return (ReadHandleLease { epoch }, None);
        }
        let taken = slot
            .entries
            .iter()
            .position(|entry| entry.key == key)
            .map(|index| slot.entries.remove(index));
        (ReadHandleLease { epoch }, taken)
    }

    pub(in crate::filesystem_media) fn restore(
        &self,
        lease: ReadHandleLease,
        handle: CachedArtifactRead,
    ) {
        let mut slot = self.slot();
        let evicted = if !slot.sealed && slot.epoch == lease.epoch {
            if let Some(pos) = slot.entries.iter().position(|e| e.key == handle.key) {
                Some(std::mem::replace(&mut slot.entries[pos], handle))
            } else {
                let evicted = (slot.entries.len() >= MAX_CACHED_READ_HANDLES)
                    .then(|| slot.entries.remove(0));
                slot.entries.push(handle);
                evicted
            }
        } else {
            Some(handle)
        };
        drop(slot);
        drop(evicted);
    }

    pub(in crate::filesystem_media) fn invalidate(&self) {
        let mut slot = self.slot();
        slot.epoch = slot.epoch.wrapping_add(1);
        let closed = std::mem::take(&mut slot.entries);
        drop(slot);
        drop(closed);
    }

    pub(in crate::filesystem_media) fn seal(&self) {
        let mut slot = self.slot();
        slot.sealed = true;
        slot.epoch = slot.epoch.wrapping_add(1);
        let closed = std::mem::take(&mut slot.entries);
        drop(slot);
        drop(closed);
    }

    fn slot(&self) -> MutexGuard<'_, ReadHandleSlot> {
        self.slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Coordinates invalidation and sealing across the append and read handle caches.
#[derive(Debug, Default)]
pub(in crate::filesystem_media) struct ArtifactHandleCaches {
    append: super::append_handle::ArtifactAppendHandleCache,
    read: ArtifactReadHandleCache,
}

impl std::ops::Deref for ArtifactHandleCaches {
    type Target = super::append_handle::ArtifactAppendHandleCache;
    fn deref(&self) -> &Self::Target {
        &self.append
    }
}

impl ArtifactHandleCaches {
    pub(in crate::filesystem_media) fn read(&self) -> &ArtifactReadHandleCache {
        &self.read
    }

    pub(in crate::filesystem_media) fn invalidate(&self) {
        self.read.invalidate();
        self.append.invalidate();
    }

    /// Every read handle closes; only append handles related to `paths` do.
    pub(in crate::filesystem_media) fn invalidate_related(&self, paths: &[String]) {
        self.read.invalidate();
        self.append.invalidate_related(paths);
    }

    pub(in crate::filesystem_media) fn seal(&self) {
        self.read.seal();
        self.append.seal();
    }
}
