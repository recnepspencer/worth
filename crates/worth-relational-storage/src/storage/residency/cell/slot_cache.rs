//! Bounded resident slot cache for cold paged regions (`proofs/lean/lazy_cold_reopen/`).
//!
//! Caches at most `MAX_CACHED_SLOTS` decoded single-record head slots for
//! unbound cold cells so repeated point/metadata reads never re-read the same
//! `RegionHeadPage` or promote the whole partition to `Head`. Bound
//! working-set cells bypass this cache so dropping a caller's lease immediately
//! returns its working-set charge.
use std::sync::{Mutex, PoisonError};

use crate::storage::residency::slot_lease::{RegionRecordLocus, RelationalRegionSlotLease};

const MAX_CACHED_SLOTS: usize = 32;

#[derive(Debug, Default)]
pub(super) struct BoundedSlotCache {
    entries: Mutex<Vec<(RegionRecordLocus, RelationalRegionSlotLease)>>,
}

impl BoundedSlotCache {
    pub(super) fn get(&self, locus: RegionRecordLocus) -> Option<RelationalRegionSlotLease> {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let pos = entries.iter().position(|(key, _)| *key == locus)?;
        let entry = entries.remove(pos);
        let lease = entry.1.clone();
        entries.push(entry);
        Some(lease)
    }

    pub(super) fn insert(&self, locus: RegionRecordLocus, lease: RelationalRegionSlotLease) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(pos) = entries.iter().position(|(key, _)| *key == locus) {
            entries.remove(pos);
        } else if entries.len() >= MAX_CACHED_SLOTS {
            entries.remove(0);
        }
        entries.push((locus, lease));
    }

    pub(super) fn len(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    pub(super) fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}
