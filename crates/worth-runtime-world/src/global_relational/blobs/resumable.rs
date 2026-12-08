use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};

use worth_foundational::{facade::HomeIncarnation, time::MonotonicInstant};

use super::{BlobStageDenial, BlobStageUpload, BlobStaging, MAX_STAGINGS};

#[derive(Default)]
pub(super) struct ResumableReservations {
    pub(super) uploads: BTreeMap<[u8; 16], u64>,
    pub(super) bytes: u64,
    restored: bool,
    busy: BTreeSet<[u8; 16]>,
    cursor: Option<[u8; 16]>,
}

/// Exclusive activity on one durable upload in a serving Home.
pub struct ResumableStageClaim<'home> {
    owner: &'home BlobStaging,
    id: [u8; 16],
    bytes: u64,
    finalizing: bool,
}

impl BlobStaging {
    /// Readmits the bounded quota inventory once per serving Home. Manifest
    /// authentication and offsets remain owned by the durable catalog.
    #[doc(hidden)]
    pub fn restore_resumables<E: From<BlobStageDenial>>(
        &self,
        read: impl FnOnce() -> Result<BTreeMap<[u8; 16], u64>, E>,
    ) -> Result<(), E> {
        let mut state = self.lock()?;
        if !state.resumable.restored {
            let uploads = read()?;
            let bytes = uploads
                .values()
                .try_fold(0u64, |sum, bytes| sum.checked_add(*bytes))
                .filter(|_| uploads.len() <= MAX_STAGINGS)
                .ok_or(BlobStageDenial::Unavailable)?;
            state.resumable.uploads = uploads;
            state.resumable.bytes = bytes;
            state.resumable.restored = true;
        }
        Ok(())
    }

    /// Selects the durable manifest before charging its quota in this Home.
    #[doc(hidden)]
    pub fn create_resumable<E: From<BlobStageDenial>>(
        &self,
        id: [u8; 16],
        maximum: u64,
        quota: u64,
        persist: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        let mut state = self.lock()?;
        if !state.resumable.restored || state.resumable.uploads.contains_key(&id) {
            return Err(BlobStageDenial::Unavailable.into());
        }
        let reserved = state
            .resumable
            .bytes
            .checked_add(maximum)
            .filter(|&bytes| bytes.saturating_add(state.used_bytes) <= quota)
            .filter(|_| state.resumable.uploads.len() + state.leases.len() < MAX_STAGINGS)
            .ok_or(BlobStageDenial::QuotaExceeded)?;
        persist()?;
        state.resumable.uploads.insert(id, maximum);
        state.resumable.bytes = reserved;
        Ok(())
    }

    #[doc(hidden)]
    pub fn claim_resumable(
        &self,
        id: [u8; 16],
    ) -> Result<Option<ResumableStageClaim<'_>>, BlobStageDenial> {
        let mut state = self.lock()?;
        let bytes = *state
            .resumable
            .uploads
            .get(&id)
            .ok_or(BlobStageDenial::Unavailable)?;
        Ok(state
            .resumable
            .busy
            .insert(id)
            .then(|| ResumableStageClaim {
                owner: self,
                id,
                bytes,
                finalizing: false,
            }))
    }

    #[doc(hidden)]
    pub fn resumable_candidates(&self, limit: usize) -> Result<Vec<[u8; 16]>, BlobStageDenial> {
        let mut state = self.lock()?;
        let start = state.resumable.cursor.map_or(Unbounded, Excluded);
        let uploads = &state.resumable.uploads;
        let candidates: Vec<_> = uploads
            .range((start, Unbounded))
            .chain(uploads.iter())
            .map(|(id, _)| *id)
            .take(limit.min(uploads.len()))
            .collect();
        state.resumable.cursor = candidates.last().copied();
        Ok(candidates)
    }
}

impl<'home> ResumableStageClaim<'home> {
    /// A final copy uses the reservation already charged for this upload.
    #[doc(hidden)]
    pub fn reserve_finalization(
        &mut self,
        incarnation: HomeIncarnation,
        principal: [u8; 32],
        now: MonotonicInstant,
        quota: u64,
    ) -> Result<BlobStageUpload<'home>, BlobStageDenial> {
        if self.finalizing {
            return Err(BlobStageDenial::Unavailable);
        }
        let upload =
            self.owner
                .reserve_with_credit(incarnation, principal, now, quota, self.bytes)?;
        self.finalizing = true;
        Ok(upload)
    }

    /// Releases quota only after the manifest and its segments are deleted.
    #[doc(hidden)]
    pub fn removed(self) -> Result<(), BlobStageDenial> {
        let mut state = self.owner.lock()?;
        if let Some(bytes) = state.resumable.uploads.remove(&self.id) {
            state.resumable.bytes -= bytes;
        }
        Ok(())
    }
}

impl Drop for ResumableStageClaim<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.owner.state.lock() {
            state.resumable.busy.remove(&self.id);
        }
    }
}
