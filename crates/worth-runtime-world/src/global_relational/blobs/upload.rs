use super::{BlobStageDenial, BlobStaging, LeasePhase, StagedBlob, StagedBlobId, LEASE_DURATION};
use worth_foundational::time::MonotonicInstant;

/// One open upload's reservation. Unfinished reservations release on drop.
#[must_use = "finish the reservation only after the backing upload seals"]
pub struct BlobStageUpload<'home> {
    owner: &'home BlobStaging,
    id: StagedBlobId,
    quota: u64,
    credit: u64,
    finished: bool,
}

impl<'home> BlobStageUpload<'home> {
    pub(super) fn new(
        owner: &'home BlobStaging,
        id: StagedBlobId,
        quota: u64,
        credit: u64,
    ) -> Self {
        Self {
            owner,
            id,
            quota,
            credit,
            finished: false,
        }
    }

    pub const fn id(&self) -> StagedBlobId {
        self.id
    }

    /// Charges before the backing upload is allowed to accept these bytes.
    pub fn reserve_bytes(&mut self, bytes: u64) -> Result<(), BlobStageDenial> {
        let mut state = self.owner.lock()?;
        let total = state
            .used_bytes
            .checked_add(bytes)
            .filter(|&total| {
                total.saturating_add(state.resumable.bytes.saturating_sub(self.credit))
                    <= self.quota
            })
            .ok_or(BlobStageDenial::QuotaExceeded)?;
        let lease = state
            .leases
            .get_mut(&self.id)
            .ok_or(BlobStageDenial::Unavailable)?;
        lease.bytes += bytes;
        state.used_bytes = total;
        Ok(())
    }

    /// Records the completed upload in staging custody.
    pub fn finish(
        mut self,
        digest: [u8; 32],
        byte_len: u64,
        now: MonotonicInstant,
    ) -> Result<StagedBlob, BlobStageDenial> {
        let expires = now
            .checked_add(LEASE_DURATION)
            .ok_or(BlobStageDenial::Unavailable)?;
        let mut state = self
            .owner
            .state
            .lock()
            .map_err(|_| BlobStageDenial::Unavailable)?;
        let lease = state
            .leases
            .get_mut(&self.id)
            .filter(|lease| lease.bytes == byte_len && matches!(lease.phase, LeasePhase::Uploading))
            .ok_or(BlobStageDenial::Unavailable)?;
        lease.expires = expires;
        lease.phase = LeasePhase::Ready(digest);
        self.finished = true;
        Ok(StagedBlob {
            id: self.id,
            digest,
            byte_len,
        })
    }
}

impl Drop for BlobStageUpload<'_> {
    fn drop(&mut self) {
        if !self.finished
            && let Ok(mut state) = self.owner.lock()
        {
            state.retire(self.id);
        }
    }
}
