use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurableInlineRecordPlacement, DurablePhysicalRootManifest,
    PersistedRecordIdentity,
};

use super::super::RecordPublicationDirector;
use crate::physical_runtime::record_serving::{
    access::manifest_routing::{ManifestDiscoveryCounterSnapshot, ManifestReader},
    planning::{
        batch_placement::append_operation_allocation_bytes,
        inline_plan_failure::manifest_lookup_failure, reusable_inline_tail::last_inline_placement,
    },
    RecordAppendDenial, RecordAppendError,
};
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalManifestCapacityTransition, PhysicalMutationIdentity,
    PreparedPhysicalMutation,
};

pub(in super::super) enum InlineRewriteAnchor {
    Tail,
    Prepared(DurableInlineRecordPlacement),
    Recovered(PersistedRecordIdentity),
}

pub(in super::super) struct InlineRewritePlan {
    pub(in super::super) anchor: InlineRewriteAnchor,
    pub(in super::super) pages: u32,
    pub(in super::super) allocation_bytes: u64,
    pub(in super::super) placement: AdmittedRecordPlacementPolicy,
    pub(in super::super) capacity_transition: PhysicalManifestCapacityTransition,
    pub(in super::super) source_root_generation: u64,
    pub(in super::super) mutation: PhysicalMutationIdentity,
    pub(in super::super) fingerprint: [u8; 32],
}

impl InlineRewritePlan {
    pub(in super::super) fn from_live(
        director: &RecordPublicationDirector,
        prepared: &PreparedPhysicalMutation,
    ) -> Self {
        Self {
            anchor: prepared
                .rewrite_anchor()
                .map_or(InlineRewriteAnchor::Tail, InlineRewriteAnchor::Prepared),
            pages: prepared.rewrite_pages(),
            allocation_bytes: append_operation_allocation_bytes(
                director.roots.format,
                prepared.placement(),
                &prepared.duplicate_prepared_batch(),
                None,
                false,
            ),
            placement: prepared.placement(),
            capacity_transition: prepared.manifest_capacity_transition(),
            source_root_generation: prepared.source_root_generation(),
            mutation: prepared.mutation_identity(),
            fingerprint: prepared.request_fingerprint().bytes(),
        }
    }

    pub(in super::super) fn resolve(
        &self,
        director: &RecordPublicationDirector,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        root: &DurablePhysicalRootManifest,
    ) -> Result<DurableInlineRecordPlacement, RecordAppendError> {
        let damaged = || RecordAppendError::Denied(RecordAppendDenial::PublishedLayoutDamaged);
        let anchor = match self.anchor {
            InlineRewriteAnchor::Tail => last_inline_placement(
                allocation,
                director.roots.residency.clone(),
                director.roots.format,
                director.roots.access,
                root,
                self.placement,
            )?
            .ok_or_else(damaged)?,
            InlineRewriteAnchor::Prepared(anchor) => anchor,
            InlineRewriteAnchor::Recovered(record) => {
                let located = ManifestReader::serving(
                    director.roots.residency.clone(),
                    director.roots.format,
                    director.roots.access,
                    root.clone(),
                )
                .locate(
                    allocation,
                    record,
                    &mut ManifestDiscoveryCounterSnapshot::default(),
                )
                .map_err(manifest_lookup_failure)?;
                let Some(CurrentPhysicalRecordPlacement::Inline(anchor)) = located else {
                    return Err(damaged());
                };
                anchor
            }
        };
        (anchor.segment_page_capacity() == self.placement.segment_pages().get())
            .then_some(anchor)
            .ok_or_else(damaged)
    }
}
