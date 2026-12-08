use std::sync::Arc;

use worth_store_physical_format::store_namespace::StableStoreIdentity;

use super::{pool::PoolInner, FrameStaging, PhysicalResidencyDenial, PhysicalResidencyLimits};

#[derive(Debug)]
pub struct FrameStagingOwner {
    pool: FrameStaging,
    candidate_clean: CandidateFrameCleanAuthority,
    writeback_clean: FrameWritebackCleanAuthority,
}

#[derive(Debug)]
pub struct CandidateFrameCleanAuthority {
    owner: Arc<PoolInner>,
}

#[derive(Debug)]
pub struct FrameWritebackCleanAuthority {
    owner: Arc<PoolInner>,
}

impl FrameStagingOwner {
    pub fn open(
        store: StableStoreIdentity,
        limits: PhysicalResidencyLimits,
    ) -> Result<Self, PhysicalResidencyDenial> {
        let pool = FrameStaging::open(store, limits)?;
        Ok(Self {
            candidate_clean: CandidateFrameCleanAuthority {
                owner: Arc::clone(&pool.inner),
            },
            writeback_clean: FrameWritebackCleanAuthority {
                owner: Arc::clone(&pool.inner),
            },
            pool,
        })
    }

    pub fn into_parts(
        self,
    ) -> (
        FrameStaging,
        CandidateFrameCleanAuthority,
        FrameWritebackCleanAuthority,
    ) {
        (self.pool, self.candidate_clean, self.writeback_clean)
    }
}

impl CandidateFrameCleanAuthority {
    pub(in crate::physical_runtime::cache::staging) fn authorizes(
        &self,
        owner: &Arc<PoolInner>,
    ) -> bool {
        Arc::ptr_eq(&self.owner, owner)
    }
}

impl FrameWritebackCleanAuthority {
    pub(in crate::physical_runtime::cache::staging) fn authorizes(
        &self,
        owner: &Arc<PoolInner>,
    ) -> bool {
        Arc::ptr_eq(&self.owner, owner)
    }
}
