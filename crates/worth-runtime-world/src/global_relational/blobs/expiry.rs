use super::{BlobStageDenial, BlobStaging, LeasePhase, StagedBlobId};
use std::cmp::Ordering;
use std::ops::Bound::{Excluded, Unbounded};
use worth_foundational::time::MonotonicInstant;

/// A single expired lease reserved against attachment while the backing
/// object is deleted. A failed deletion leaves the expired lease for retry.
#[must_use = "settle a confirmed media deletion"]
pub struct ExpiredBlobStaging<'home> {
    owner: &'home BlobStaging,
    id: StagedBlobId,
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
    ) -> Result<Option<ExpiredBlobStaging<'_>>, BlobStageDenial> {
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
        state.sweep_cursor = Some(id);
        let Some(digest) = selected else {
            return Ok(None);
        };
        state.leases.get_mut(&id).expect("selected staging").phase = LeasePhase::Sweeping(digest);
        Ok(Some(ExpiredBlobStaging {
            owner: self,
            id,
            deleted: false,
        }))
    }
}

impl ExpiredBlobStaging<'_> {
    pub const fn id(&self) -> StagedBlobId {
        self.id
    }

    pub fn deleted(mut self) {
        self.deleted = true;
    }
}

impl Drop for ExpiredBlobStaging<'_> {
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
