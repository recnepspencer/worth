use worth_store_physical_format::integrity::IntegrityValidatedFreeSpaceHeader;
use worth_store_physical_format::{FreeSpaceBlockReference, FreeSpaceHeaderScopeIdentity};

use super::super::super::admission::require_observed_recovery_source;
use super::super::super::{
    ObservedRecoverySource, RecoveryIntegrityIngressCounters, RecoveryIntegrityIngressRejection,
};

pub(crate) struct IntegrityAdmittedFreeSpaceHeader<'media> {
    validated: IntegrityValidatedFreeSpaceHeader<'media>,
}

pub(crate) struct FreeSpaceHeaderProjection {
    pub identity: FreeSpaceHeaderScopeIdentity,
    pub root: Option<FreeSpaceBlockReference>,
    pub node_capacity: u16,
    pub segment_page_capacity: u32,
    pub entry_count: u64,
    pub next_segment: u64,
    pub next_page: u64,
    pub next_extent: u64,
    pub next_arena: u64,
    pub tier_epoch_start: Option<u64>,
    pub arena_capacity: u64,
    pub arena_alignment: u64,
    pub next_block: u64,
}

impl<'media> IntegrityAdmittedFreeSpaceHeader<'media> {
    pub(in crate::integrity_ingress) fn bind(
        source: ObservedRecoverySource<'media>,
        validated: IntegrityValidatedFreeSpaceHeader<'media>,
    ) -> Result<Self, RecoveryIntegrityIngressRejection> {
        require_observed_recovery_source(&source, validated.scope(), |input| {
            validated.matches_input(input)
        })?;
        Ok(Self { validated })
    }

    pub(crate) fn project(
        &self,
        counters: &mut RecoveryIntegrityIngressCounters,
    ) -> FreeSpaceHeaderProjection {
        counters.record_owner_projection();
        FreeSpaceHeaderProjection {
            identity: self.validated.identity(),
            root: self.validated.root(),
            node_capacity: self.validated.node_capacity(),
            segment_page_capacity: self.validated.segment_page_capacity(),
            entry_count: self.validated.entry_count(),
            next_segment: self.validated.next_segment(),
            next_page: self.validated.next_page(),
            next_extent: self.validated.next_extent(),
            next_arena: self.validated.next_arena(),
            tier_epoch_start: self.validated.tier_epoch_start(),
            arena_capacity: self.validated.arena_capacity(),
            arena_alignment: self.validated.arena_alignment(),
            next_block: self.validated.next_block(),
        }
    }
}

#[cfg(test)]
pub(super) fn owner_valid_compile_contract() {
    fn bind<'media>(
        source: ObservedRecoverySource<'media>,
        validated: IntegrityValidatedFreeSpaceHeader<'media>,
    ) {
        let _ = IntegrityAdmittedFreeSpaceHeader::bind(source, validated);
    }
    let _ = bind;
}
