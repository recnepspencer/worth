use worth_store_physical_format::{
    DurablePhysicalRootManifest, PersistedRecordIdentity, PhysicalRewriteRedo,
};

use super::{append, RecordPublicationDirector, StagingFailure};
use crate::physical_runtime::{
    durability::WalBoundPhysicalDataPlan,
    record_serving::{
        planning::batch_placement::append_operation_allocation_bytes,
        PreparedPhysicalRootProjection, RecordAppendBatch,
    },
    recovery::replay_wal::RedoMember,
    AdmittedRecordPlacementPolicy, PhysicalManifestCapacityTransition,
    RecoveryReplayReason as Replay,
};

use super::super::{
    extent_record_rewrite::ExtentRewritePlan,
    rewrite_anchor::{InlineRewriteAnchor, InlineRewritePlan},
};

impl RecordPublicationDirector {
    pub(super) fn reconstruct_rewrite(
        &self,
        member: &RedoMember,
        redo: PhysicalRewriteRedo,
        base: &DurablePhysicalRootManifest,
        placement: AdmittedRecordPlacementPolicy,
    ) -> Result<(PreparedPhysicalRootProjection, WalBoundPhysicalDataPlan), StagingFailure> {
        let group = member.binding.group();
        if group.member_count().get() != 1
            || redo.source_root_generation() != base.generation()
            || redo.group() != group.group_identity().bytes()
            || redo.operation() != member.binding.fingerprint().bytes()
            || redo.candidate_bytes() > 256 * 1024
        {
            return Err(Replay::RewriteBinding.into());
        }
        let identity = redo.record_identity();
        let record = PersistedRecordIdentity::new(
            identity[..16].try_into().unwrap(),
            u64::from_le_bytes(identity[16..24].try_into().unwrap()),
        )
        .filter(|_| identity[24..] == [0; 8])
        .ok_or(Replay::RewriteBinding)?;
        let (data, root) = if let Some(destination) = redo.extent_arena() {
            let source = self
                .current_extent_source(base, record)
                .map_err(|failure| append(Replay::RewriteSource, failure))?;
            self.build_extent_rewrite(
                ExtentRewritePlan {
                    source_root_generation: base.generation(),
                    placement,
                    capacity_transition: PhysicalManifestCapacityTransition::PreserveCurrent,
                    mutation: member.binding.mutation(),
                    fingerprint: redo.operation(),
                    destination: Some(destination),
                },
                source,
            )
        } else {
            let page = self.format.declaration().page_size().bytes();
            if !redo.source_length().is_multiple_of(page) {
                return Err(Replay::RewriteBinding.into());
            }
            let batch = RecordAppendBatch::from_prepared_record_bytes(vec![vec![0]]);
            self.build_inline_rewrite(InlineRewritePlan {
                anchor: InlineRewriteAnchor::Recovered(record),
                pages: redo.source_length() / page,
                allocation_bytes: append_operation_allocation_bytes(
                    self.format,
                    placement,
                    &batch,
                    None,
                    false,
                ),
                placement,
                capacity_transition: PhysicalManifestCapacityTransition::PreserveCurrent,
                source_root_generation: base.generation(),
                mutation: member.binding.mutation(),
                fingerprint: redo.operation(),
            })
        }
        .map_err(|failure| append(Replay::RewriteSource, failure))?;
        let data = data
            .bind(member.binding.member().lsn_range())
            .map_err(|_| Replay::RewriteBinding)?;
        if data.rewrite().map(|built| {
            built
                .with_group(redo.group())
                .with_page_lsn(redo.page_lsn())
        }) != Some(redo)
        {
            return Err(Replay::RewriteBinding.into());
        }
        Ok((root, data))
    }
}
