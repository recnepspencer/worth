use super::PhysicalFrameLease;
use crate::physical_runtime::cache::staging::pool_ownership::CandidateFrameCleanAuthority;
use crate::physical_runtime::cache::staging::{
    PhysicalResidencyDenial, PhysicalResidencyIncarnation,
};

#[derive(Debug)]
pub struct DirtyPhysicalFrame {
    pub(crate) lease: Option<PhysicalFrameLease>,
}

impl DirtyPhysicalFrame {
    pub fn pool_incarnation(&self) -> PhysicalResidencyIncarnation {
        self.lease
            .as_ref()
            .expect("dirty frame lease is present")
            .owner
            .incarnation()
    }

    pub fn bytes(&self) -> &[u8] {
        self.lease
            .as_ref()
            .expect("dirty frame lease is present")
            .bytes
            .as_slice()
    }

    pub fn complete_candidate_publication(
        mut self,
        authority: &CandidateFrameCleanAuthority,
    ) -> Result<PhysicalFrameLease, PhysicalResidencyDenial> {
        let lease = self.lease.as_ref().expect("dirty frame lease is present");
        if !authority.authorizes(&lease.owner) {
            return Err(PhysicalResidencyDenial::CandidateCleanAuthorityMismatch);
        }
        let lease = self.lease.take().expect("dirty frame lease is present");
        lease.owner.publish_clean(lease.key)?;
        Ok(lease)
    }

    /// Makes committed candidate bytes readable before writeback. Readers
    /// then hit this frame; it stays dirty until
    /// [`Self::complete_candidate_publication`] or writeback cleans it.
    pub fn expose_committed_candidate(&self) -> Result<(), PhysicalResidencyDenial> {
        let lease = self.lease.as_ref().expect("dirty frame lease is present");
        lease.owner.expose_committed_candidate(lease.key)
    }

    pub fn discard_candidate(mut self) -> Result<(), PhysicalResidencyDenial> {
        let lease = self.lease.take().expect("dirty frame lease is present");
        lease.owner.discard_dirty_candidate(lease.key)
    }
}
