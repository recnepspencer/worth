use crate::physical_runtime::cache::staging::pool::PoolInner;
use crate::physical_runtime::cache::staging::pool_ownership::FrameWritebackCleanAuthority;
use crate::physical_runtime::cache::staging::{PhysicalFrameKey, PhysicalResidencyDenial};
use std::sync::Arc;

#[derive(Debug)]
pub struct PhysicalWritebackClaim {
    pub(in crate::physical_runtime::cache::staging) owner: Arc<PoolInner>,
    pub(in crate::physical_runtime::cache::staging) key: PhysicalFrameKey,
    pub(in crate::physical_runtime::cache::staging) bytes:
        Arc<crate::physical_runtime::cache::FrameBytes>,
    pub(in crate::physical_runtime::cache::staging) range_posture:
        super::super::PhysicalWritebackRangePosture,
    pub(in crate::physical_runtime::cache::staging) arena_identity:
        Option<worth_store_physical_format::ArenaExtentFrameIdentity>,
    pub(in crate::physical_runtime::cache::staging) _allocation:
        super::super::ForegroundWriteAllocationGrant,
    pub(in crate::physical_runtime::cache::staging) armed: bool,
}

impl PhysicalWritebackClaim {
    pub const fn key(&self) -> PhysicalFrameKey {
        self.key
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes.as_slice()
    }

    pub const fn range_posture(&self) -> super::super::PhysicalWritebackRangePosture {
        self.range_posture
    }

    pub const fn arena_identity(
        &self,
    ) -> Option<worth_store_physical_format::ArenaExtentFrameIdentity> {
        self.arena_identity
    }

    pub fn complete_writeback(
        mut self,
        authority: &FrameWritebackCleanAuthority,
    ) -> Result<(), PhysicalResidencyDenial> {
        if !authority.authorizes(&self.owner) {
            return Err(PhysicalResidencyDenial::WritebackCleanAuthorityMismatch);
        }
        self.owner.complete_writeback_claim(self.key)?;
        self.armed = false;
        Ok(())
    }
}

impl Drop for PhysicalWritebackClaim {
    fn drop(&mut self) {
        if self.armed {
            self.owner.release_writeback_claim(self.key);
        }
    }
}
