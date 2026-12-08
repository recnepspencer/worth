//! Sealed-page repacking: one root step that moves a sparse sealed
//! generation's live records onto fresh tail pages and removes every page of
//! that generation from segment membership, so its file is no longer read.
//!
//! Records keep their identities and route metadata; only placements change.
//! Empty generations publish a membership-only WAL member. The step's
//! source root is the last root
//! that names the generation, so the file is charged displaced over exactly
//! the roots from the one that created it through that source root: a pin,
//! lease or reader on any of them keeps the file, and one on an older root,
//! which never read it, does not.
//!
//! The generation is read once per root (`SealedRepackSource`): preparation
//! reuses selection's scan under the root it was read under and re-reads it
//! under any other, and planning uses the scan preparation carried or
//! refuses. Preparation admits only a generation the recovery horizon covers.

use super::selected_segment_rewrite::damaged;
use sha2::{Digest, Sha256};
use worth_proof::TransitionOutcome;

use super::super::durable_preparation::{map_record_denial, MaintenancePayload};
use super::super::RecordPublicationDirector;
use super::sealed_repack_source::SealedRepackSource;
use crate::physical_runtime::durability::{
    PhysicalMutationOperationFamily, PreparedPhysicalDataPlan, RetiredArtifact,
};
use crate::physical_runtime::record_serving::planning::batch_placement::{
    append_operation_allocation_bytes, ClassifiedBatch, MaterializedInlineInput,
};
use crate::physical_runtime::record_serving::planning::placement_context::PlacementPlanningContext;
use crate::physical_runtime::record_serving::planning::prepared_payload::prepare_payload_plan;
use crate::physical_runtime::record_serving::publication::materialize_durable_data;
use crate::physical_runtime::record_serving::{
    PreparedPhysicalRootProjection, RecordAppendBatch, RecordAppendDenial, RecordAppendError,
};
use crate::physical_runtime::{
    PhysicalMutationPreparationOutcome, PhysicalMutationPreparationSuccess,
    PhysicalMutationRequest, PreparedPhysicalMutation,
};

impl RecordPublicationDirector {
    /// Prepares the repack `candidate` names against the current root, from
    /// its scan when read under that root. A generation the recovery horizon
    /// does not cover refuses: vacating it could expose a page to redo.
    pub(in crate::physical_runtime) fn prepare_sealed_page_repack(
        &self,
        placement: crate::physical_runtime::AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        candidate: SealedRepackSource,
    ) -> PhysicalMutationPreparationOutcome {
        if let Err(outcome) = self.require_preparation_health() {
            return outcome;
        }
        if !placement.admits(self.roots.format) {
            return map_record_denial(RecordAppendDenial::PlacementFormatMismatch);
        }
        let (root, _) = self.roots.root_owner.snapshot();
        let target = candidate.target();
        // A membership-only member occupies one LSN.
        let source = match self.current_repack_source(&root, candidate) {
            Ok(Some(source)) if source.covered_by(self.sealed_repack_horizon()) => source,
            Ok(_) => return map_record_denial(RecordAppendDenial::RewriteSpanNotLive),
            Err(RecordAppendError::Denied(denial)) => return map_record_denial(denial),
            Err(_) => return map_record_denial(RecordAppendDenial::PublishedLayoutDamaged),
        };
        let batch = source
            .scan()
            .live
            .iter()
            .map(|record| record.bytes.clone())
            .collect::<Vec<_>>();
        let batch_bytes = batch.iter().map(|record| record.len() as u64).sum::<u64>();
        let mut digest = Sha256::new();
        digest.update(b"store.physical.sealed-page-repack.v1");
        digest.update(root.generation().to_le_bytes());
        digest.update(target.segment.to_le_bytes());
        digest.update(target.generation.to_le_bytes());
        let digest = digest.finalize().into();
        let scratch =
            batch_bytes + 2 * u64::from(self.roots.format.declaration().page_size().bytes());
        let prepared = match self.prepare_maintenance_member(
            placement,
            request,
            digest,
            PhysicalMutationOperationFamily::SegmentRewrite,
            MaintenancePayload::Repack {
                records: batch,
                bytes: scratch,
            },
        ) {
            Ok(prepared) => prepared,
            Err(outcome) => return outcome,
        };
        TransitionOutcome::success(PhysicalMutationPreparationSuccess::Prepared(
            prepared.mark_sealed_page_repack(source),
        ))
        .into()
    }

    /// Plans the repack at its source root from the scan preparation carried:
    /// relocates its live records, removes its pages and charges its file.
    pub(in super::super) fn build_sealed_page_repack(
        &self,
        prepared: &PreparedPhysicalMutation,
        source: &SealedRepackSource,
    ) -> Result<(PreparedPhysicalDataPlan, PreparedPhysicalRootProjection), RecordAppendError> {
        let (current_root, current_free_space) = self.roots.root_owner.snapshot();
        if !source.read_under(&current_root) {
            return Err(RecordAppendError::Denied(
                RecordAppendDenial::RewriteSpanNotLive,
            ));
        }
        let (target, scan) = (source.target(), source.scan());
        let page_bytes = u64::from(self.roots.format.declaration().page_size().bytes());
        let (data, mut root) = if scan.live.is_empty() {
            (
                PreparedPhysicalDataPlan::RootOnly,
                PreparedPhysicalRootProjection::record_less(
                    current_root.clone(),
                    prepared.placement(),
                    std::num::NonZeroU64::new(page_bytes).ok_or_else(damaged)?,
                ),
            )
        } else {
            // Fresh pages keep a later tail copy from immediately recreating
            // the sparse sealed file the repack just vacated.
            let relocated = scan
                .live
                .iter()
                .map(|record| MaterializedInlineInput {
                    record: record.record,
                    bytes: record.bytes.clone(),
                    route_metadata: record.route_metadata,
                })
                .collect();
            self.build_relocation(prepared, &current_root, &current_free_space, relocated)?
        };
        if scan
            .pages
            .iter()
            .any(|page| root.segment_updates.contains_key(page))
        {
            return Err(damaged());
        }
        root.segment_removals.extend(scan.pages.iter().copied());
        self.roots.root_owner.note_displaced(
            prepared.mutation_identity(),
            current_root.generation(),
            RetiredArtifact::Segment {
                segment: target.segment,
                generation: target.generation,
            },
            scan.file_bytes,
        );
        Ok((data, root))
    }

    /// `candidate` when read under `root`, else `root`'s scan of its target.
    fn current_repack_source(
        &self,
        root: &worth_store_physical_format::DurablePhysicalRootManifest,
        candidate: SealedRepackSource,
    ) -> Result<Option<SealedRepackSource>, RecordAppendError> {
        if candidate.read_under(root) {
            return Ok(Some(candidate));
        }
        let page_bytes = u64::from(self.roots.format.declaration().page_size().bytes());
        let allocation = self
            .roots
            .residency
            .begin_operation(
                crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope::Maintenance,
                std::num::NonZeroU64::new(4 * page_bytes + 64 * 1024).ok_or_else(damaged)?,
            )
            .map_err(|denial| {
                RecordAppendError::Denied(RecordAppendDenial::from_residency(denial))
            })?;
        let target = candidate.target();
        Ok(self
            .scan_sealed_generation(&allocation, root, target)?
            .map(|scan| SealedRepackSource::read(target, root, scan)))
    }

    /// Appends existing identities to fresh pages without inserting routes.
    fn build_relocation(
        &self,
        prepared: &PreparedPhysicalMutation,
        current_root: &worth_store_physical_format::DurablePhysicalRootManifest,
        current_free_space: &worth_store_physical_format::DurableFreeSpaceManifestHeader,
        live: Vec<MaterializedInlineInput>,
    ) -> Result<(PreparedPhysicalDataPlan, PreparedPhysicalRootProjection), RecordAppendError> {
        let roots = &self.roots;
        let runtime = roots.runtime.upgrade().ok_or(RecordAppendError::Denied(
            RecordAppendDenial::PublicationAuthorityReleased,
        ))?;
        let batch = RecordAppendBatch::from_prepared_record_bytes(
            live.iter().map(|record| record.bytes.clone()).collect(),
        );
        let bytes = append_operation_allocation_bytes(
            roots.format,
            prepared.placement(),
            &batch,
            None,
            true,
        );
        drop(batch);
        let allocation = roots
            .residency
            .begin_foreground_write_operation(std::num::NonZeroU64::new(bytes).ok_or_else(damaged)?)
            .map_err(|denial| {
                RecordAppendError::Denied(RecordAppendDenial::from_residency(denial))
            })?;
        let classified = ClassifiedBatch::relocated(live);
        let shape = classified.identity_reservation_shape()?;
        let mut frontier = roots
            .preparation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .allocation_frontier
            .reserve(shape.segments(), shape.pages(), shape.extents())
            .ok_or(RecordAppendError::Denied(
                RecordAppendDenial::PhysicalIdentityExhausted,
            ))?;
        let arena_owner =
            roots.arena_allocation_owner(&allocation, prepared.placement(), current_free_space)?;
        let payload = prepare_payload_plan(
            PlacementPlanningContext {
                arena_owner,
                released_control_placement: None,
                allocation: &allocation,
                media: runtime.executor.record_serving_media(),
                format: roots.format,
                access: roots.access,
                current_root,
                current_free_space,
                frontier: &mut frontier,
                placement: prepared.placement(),
                residency: roots.residency.clone(),
            },
            classified,
            true,
            false,
        )?;
        let (data, mut root) = materialize_durable_data(
            payload,
            roots.format,
            std::num::NonZeroU64::new(bytes).ok_or_else(damaged)?,
            prepared.manifest_capacity_transition(),
        )?;
        // Every relocated identity is already routed by the source root.
        root.inserted_records = 0;
        for (artifact, growth_bytes) in data.retained_growth() {
            roots
                .root_owner
                .hold_rewrite_candidate(prepared.mutation_identity(), artifact, growth_bytes)
                .map_err(|()| RecordAppendError::Denied(RecordAppendDenial::RetentionPressure))?;
        }
        Ok((data, root))
    }
}
