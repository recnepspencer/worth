use super::{BlobStageDenial, BlobStaging, LeasePhase, StagedBlobId};
use std::cmp::Ordering;
use std::ops::Bound::{Excluded, Unbounded};
use worth_foundational::time::MonotonicInstant;

/// A staging reserved against attachment while the backing object is deleted.
/// A failed deletion leaves the lease available for cleanup retry.
#[must_use = "settle a confirmed media deletion"]
pub struct BlobStagingDeletion<'home> {
    owner: &'home BlobStaging,
    id: StagedBlobId,
    attempt_owned: bool,
    deleted: bool,
}

impl BlobStaging {
    /// Number of entries at the start of a bounded sweep.
    #[doc(hidden)]
    pub fn staging_count(&self) -> Result<usize, BlobStageDenial> {
        Ok(self.lock()?.leases.len())
    }

    /// Visits at most one entry of the bounded staging table.
    #[doc(hidden)]
    pub fn next_expired(
        &self,
        now: MonotonicInstant,
    ) -> Result<Option<BlobStagingDeletion<'_>>, BlobStageDenial> {
        let mut state = self.lock()?;
        let lower = state.sweep_cursor.map_or(Unbounded, Excluded);
        let next = state
            .leases
            .range((lower, Unbounded))
            .next()
            .or_else(|| state.leases.first_key_value());
        let Some((&id, lease)) = next else {
            return Ok(None);
        };
        let selected = match lease.phase {
            LeasePhase::Ready(digest)
                if matches!(
                    now.cmp_same_epoch(lease.expires),
                    Ok(Ordering::Equal | Ordering::Greater)
                ) =>
            {
                Some(digest)
            }
            _ => None,
        };
        let attempt_owned = lease.attempt_owned;
        state.sweep_cursor = Some(id);
        let Some(digest) = selected else {
            return Ok(None);
        };
        state.leases.get_mut(&id).expect("selected staging").phase = LeasePhase::Sweeping(digest);
        Ok(Some(BlobStagingDeletion {
            owner: self,
            id,
            attempt_owned,
            deleted: false,
        }))
    }

    /// Reserves an unattached staging for deletion by its original principal.
    #[doc(hidden)]
    pub fn abort_staged(
        &self,
        id: StagedBlobId,
        principal: [u8; 32],
    ) -> Result<BlobStagingDeletion<'_>, BlobStageDenial> {
        let mut state = self.lock()?;
        let lease = state
            .leases
            .get_mut(&id)
            .filter(|lease| lease.principal == principal)
            .ok_or(BlobStageDenial::Unavailable)?;
        let LeasePhase::Ready(digest) = lease.phase else {
            return Err(BlobStageDenial::Unavailable);
        };
        let attempt_owned = lease.attempt_owned;
        lease.phase = LeasePhase::Sweeping(digest);
        Ok(BlobStagingDeletion {
            owner: self,
            id,
            attempt_owned,
            deleted: false,
        })
    }
}

impl BlobStagingDeletion<'_> {
    pub const fn id(&self) -> StagedBlobId {
        self.id
    }

    pub const fn attempt_owned(&self) -> bool {
        self.attempt_owned
    }

    pub fn deleted(mut self) {
        self.deleted = true;
    }
}

impl Drop for BlobStagingDeletion<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.owner.lock() {
            if self.deleted {
                state.retire(self.id);
            } else if let Some(lease) = state.leases.get_mut(&self.id)
                && let LeasePhase::Sweeping(digest) = lease.phase
            {
                lease.phase = LeasePhase::Ready(digest);
            }
        }
    }
}
