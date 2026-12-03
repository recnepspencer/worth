//! The open handle of the artifact most recently appended through one media
//! owner, kept so sequential appends and file synchronizations of the active
//! WAL segment skip reopening its directory and file and re-deriving its
//! mutation sequence.
//!
//! Only a completed append caches its handle. A synchronization uses the
//! cached handle when it names the same artifact and otherwise opens its own,
//! leaving the cache untouched, so a checkpoint synchronizing other artifacts
//! never closes the segment's handle. A mutation admitted with paths (create,
//! delete, rename, replace, truncate, write, directory create or sync) closes
//! the handle before its effect only when one of its paths is related to the
//! cached artifact: the same key, or a key naming a directory above the other
//! (`keys_related`); its effect cannot change which file an unrelated path
//! names. A mutation admitted without paths, lost ownership and owner close
//! always close it first, and a failed or indeterminate append or
//! synchronization through it closes it too. While a fault schedule is
//! installed nothing is cached, so fault courts see the exact
//! open-per-operation sequence. The lifecycle is modeled and proved in
//! `specs/lean/wal_append_handle`.
use std::sync::{Mutex, MutexGuard};

use super::super::file_mutation_sequence::FileMutationSequence;

#[derive(Debug, Default)]
pub(in crate::filesystem_media) struct ArtifactAppendHandleCache {
    slot: Mutex<AppendHandleSlot>,
}

/// `epoch` advances on every invalidation that may reach a handle taken out
/// for one operation (`leased` names each one out), so a taken handle returns
/// only when no such invalidation happened while it was out. `sealed`
/// permanently disables caching once mutation ownership is lost.
#[derive(Debug, Default)]
struct AppendHandleSlot {
    epoch: u64,
    sealed: bool,
    cached: Option<CachedArtifactAppend>,
    next_ticket: u64,
    leased: Vec<(u64, String)>,
}

/// One open read-write artifact file and its owner-local mutation sequence.
#[derive(Debug)]
pub(in crate::filesystem_media) struct CachedArtifactAppend {
    key: String,
    pub(in crate::filesystem_media) file: cap_std::fs::File,
    pub(in crate::filesystem_media) sequence: FileMutationSequence,
}

/// Permission to return a handle: the epoch observed when it was taken and
/// the ticket naming the taken artifact until it returns or is dropped.
#[must_use]
pub(in crate::filesystem_media) struct AppendHandleLease<'cache> {
    cache: &'cache ArtifactAppendHandleCache,
    epoch: u64,
    ticket: Option<u64>,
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
    /// Takes the cached handle when it opens exactly `key`; a handle of any
    /// other artifact stays cached. The lease returns a handle via `restore`.
    pub(in crate::filesystem_media) fn take(
        &self,
        key: &str,
    ) -> (AppendHandleLease<'_>, Option<CachedArtifactAppend>) {
        let mut slot = self.slot();
        let ticket = slot.next_ticket;
        slot.next_ticket = ticket.wrapping_add(1);
        slot.leased.push((ticket, key.to_owned()));
        let hit = slot.cached.as_ref().is_some_and(|open| open.key == key);
        let cached = if hit { slot.cached.take() } else { None };
        let lease = AppendHandleLease {
            cache: self,
            epoch: slot.epoch,
            ticket: Some(ticket),
        };
        drop(slot);
        (lease, cached)
    }

    /// Caches `handle` for the next append, closing the one it displaces,
    /// unless an invalidation that may reach it or a seal happened since
    /// `lease` was issued, in which case it closes here.
    pub(in crate::filesystem_media) fn restore(
        &self,
        mut lease: AppendHandleLease<'_>,
        handle: CachedArtifactAppend,
    ) {
        let mut slot = self.slot();
        slot.return_lease(lease.ticket.take());
        let closed = if !slot.sealed && slot.epoch == lease.epoch {
            slot.cached.replace(handle)
        } else {
            Some(handle)
        };
        drop(slot);
        drop(closed);
    }

    /// Closes the cached handle before a mutation admitted without paths
    /// takes effect.
    pub(in crate::filesystem_media) fn invalidate(&self) {
        let mut slot = self.slot();
        slot.epoch = slot.epoch.wrapping_add(1);
        let closed = slot.cached.take();
        drop(slot);
        drop(closed);
    }

    /// Closes the cached handle when it is related to one of `paths`, and
    /// voids the outstanding leases when one of them is, before a mutation
    /// admitted with those paths takes effect.
    pub(in crate::filesystem_media) fn invalidate_related(&self, paths: &[String]) {
        let related = |key: &str| paths.iter().any(|path| keys_related(path, key));
        let mut slot = self.slot();
        let cached = slot.cached.as_ref().is_some_and(|open| related(&open.key));
        if !cached && !slot.leased.iter().any(|(_, key)| related(key)) {
            return;
        }
        slot.epoch = slot.epoch.wrapping_add(1);
        let closed = if cached { slot.cached.take() } else { None };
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
        self.slot().cached.as_ref().map(|open| open.key.clone())
    }

    fn slot(&self) -> MutexGuard<'_, AppendHandleSlot> {
        self.slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl AppendHandleSlot {
    fn return_lease(&mut self, ticket: Option<u64>) {
        if let Some(ticket) = ticket {
            self.leased.retain(|(leased, _)| *leased != ticket);
        }
    }
}

impl Drop for AppendHandleLease<'_> {
    fn drop(&mut self) {
        if let Some(ticket) = self.ticket.take() {
            self.cache.slot().return_lease(Some(ticket));
        }
    }
}

/// Whether two coordination keys may name the same file, or one a directory
/// above the other. ASCII case is ignored, and a key holding a non-ASCII byte
/// or `~` (a possible 8.3 short name) is related to every key, so two
/// spellings a case-insensitive or short-name filesystem resolves to one file
/// are always related. Artifact tree components hold no separator, no
/// trailing dot or space and no stream name (`validate_component`).
pub(in crate::filesystem_media) fn keys_related(left: &str, right: &str) -> bool {
    let aliasable = |key: &str| !key.is_ascii() || key.contains('~');
    if aliasable(left) || aliasable(right) {
        return true;
    }
    let (short, long) = if left.len() <= right.len() {
        (left.as_bytes(), right.as_bytes())
    } else {
        (right.as_bytes(), left.as_bytes())
    };
    long[..short.len()].eq_ignore_ascii_case(short)
        && long.get(short.len()).is_none_or(|next| *next == b'/')
}
