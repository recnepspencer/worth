//! Bounded read-only artifact handle cache owned beside the append and range
//! write handle slots.
//!
//! Invalidated on every non-append mutation, lost ownership, and owner close
//! through `ArtifactHandleCaches`, and disabled whenever a fault schedule
//! is installed so fault courts observe exact open-per-operation sequences.
use std::sync::{Mutex, MutexGuard};

use super::append_handle::{AppendHandleLease, ArtifactAppendHandleCache, CachedArtifactAppend};

const MAX_CACHED_READ_HANDLES: usize = 8;

#[derive(Debug, Default)]
struct ArtifactReadHandleCache {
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
    fn take(&self, key: &str) -> (ReadHandleLease, Option<CachedArtifactRead>) {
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

    fn restore(&self, lease: ReadHandleLease, handle: CachedArtifactRead) {
        let mut slot = self.slot();
        let evicted = if !slot.sealed && slot.epoch == lease.epoch {
            if let Some(pos) = slot.entries.iter().position(|e| e.key == handle.key) {
                Some(std::mem::replace(&mut slot.entries[pos], handle))
            } else {
                let evicted =
                    (slot.entries.len() >= MAX_CACHED_READ_HANDLES).then(|| slot.entries.remove(0));
                slot.entries.push(handle);
                evicted
            }
        } else {
            Some(handle)
        };
        drop(slot);
        drop(evicted);
    }

    fn invalidate(&self) {
        let mut slot = self.slot();
        slot.epoch = slot.epoch.wrapping_add(1);
        let closed = std::mem::take(&mut slot.entries);
        drop(slot);
        drop(closed);
    }

    fn seal(&self) {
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

/// Coordinates invalidation and sealing across the append and read handle
/// caches and the range write slot. The range slot is a second slot of the
/// append slot's kind (`append_handle`), with the same lifecycle: it keeps
/// the file a completed range write of an existing artifact used, so the next
/// write to that artifact reopens nothing (`range_write::handle_reuse`).
#[derive(Debug, Default)]
pub(in crate::filesystem_media) struct ArtifactHandleCaches {
    append: ArtifactAppendHandleCache,
    range: ArtifactAppendHandleCache,
    read: ArtifactReadHandleCache,
}

impl ArtifactHandleCaches {
    pub(in crate::filesystem_media) fn take_append(
        &self,
        key: &str,
    ) -> (AppendHandleLease<'_>, Option<CachedArtifactAppend>) {
        self.append.take(key)
    }

    pub(in crate::filesystem_media) fn restore_append(
        &self,
        lease: AppendHandleLease<'_>,
        handle: CachedArtifactAppend,
    ) {
        self.append.restore(lease, handle);
    }

    pub(in crate::filesystem_media) fn take_range(
        &self,
        key: &str,
    ) -> (AppendHandleLease<'_>, Option<CachedArtifactAppend>) {
        self.range.take(key)
    }

    pub(in crate::filesystem_media) fn restore_range(
        &self,
        lease: AppendHandleLease<'_>,
        handle: CachedArtifactAppend,
    ) {
        self.range.restore(lease, handle);
    }

    pub(in crate::filesystem_media) fn take_read(
        &self,
        key: &str,
    ) -> (ReadHandleLease, Option<CachedArtifactRead>) {
        self.read.take(key)
    }

    pub(in crate::filesystem_media) fn restore_read(
        &self,
        lease: ReadHandleLease,
        handle: CachedArtifactRead,
    ) {
        self.read.restore(lease, handle);
    }

    #[cfg(test)]
    pub(in crate::filesystem_media) fn cached_append_key(&self) -> Option<String> {
        self.append.cached_key()
    }

    #[cfg(test)]
    pub(in crate::filesystem_media) fn cached_range_key(&self) -> Option<String> {
        self.range.cached_key()
    }

    pub(in crate::filesystem_media) fn invalidate(&self) {
        self.read.invalidate();
        self.append.invalidate();
        self.range.invalidate();
    }

    /// Every read handle closes; only append and range handles related to
    /// `paths` do.
    pub(in crate::filesystem_media) fn invalidate_related(&self, paths: &[String]) {
        self.read.invalidate();
        self.append.invalidate_related(paths);
        self.range.invalidate_related(paths);
    }

    /// A range write of existing files changes no name, so the range slot is
    /// kept for the write to take; read and related append handles close as
    /// for any other write.
    pub(in crate::filesystem_media) fn invalidate_for_range_write(&self, paths: &[String]) {
        self.read.invalidate();
        self.append.invalidate_related(paths);
    }

    pub(in crate::filesystem_media) fn seal(&self) {
        self.read.seal();
        self.append.seal();
        self.range.seal();
    }
}

// A Deref implementation makes the second candidate applicable and this
// expression ambiguous. Check the actual private cache type at compile time.
#[cfg(test)]
const _: fn() = || {
    trait NoDeref<Witness> {
        fn check() {}
    }
    struct DerefPresent;
    impl<T> NoDeref<()> for T {}
    impl<T: std::ops::Deref> NoDeref<DerefPresent> for T {}

    <ArtifactHandleCaches as NoDeref<_>>::check()
};
