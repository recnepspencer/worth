//! Sealed-page repacking: one root step that moves a sparse sealed
//! generation's live records onto fresh tail pages and removes every page of
//! that generation from segment membership, so its file is no longer read.
//!
//! Records keep their identities and route metadata; only placements change.
//! A generation with nothing live is carried by relocating the root's inline
//! tail record (`sealed_page_carrier`), so every repack is the same canonical
//! relocation member, its page removals in its recovery projection. The step's
//! source root is the last root
//! that names the generation, so the file is charged displaced over exactly
//! the roots from the one that created it through that source root: a pin,
//! lease or reader on any of them keeps the file, and one on an older root,
//! which never read it, does not.

use sha2::{Digest, Sha256};
use worth_proof::TransitionOutcome;

use super::super::durable_preparation::CanonicalPayloadMaterializationObservation;
use super::durable_preparation::{map_record_denial, PhysicalMutationPreparationAdmission};
use super::selected_segment_rewrite::admitted_terminal;
use super::RecordPublicationDirector;
use crate::physical_runtime::durability::{
    PhysicalMutationOperationFamily, PreparedPhysicalDataPlan, RetiredArtifact,
};
use crate::physical_runtime::record_serving::planning::batch_placement::{
    append_operation_allocation_bytes, ClassifiedBatch,
};
use crate::physical_runtime::record_serving::planning::placement_context::PlacementPlanningContext;
use crate::physical_runtime::record_serving::planning::prepared_payload::prepare_payload_plan;
use crate::physical_runtime::record_serving::publication::materialize_durable_data;
use crate::physical_runtime::record_serving::{
    PreparedPhysicalRootProjection, RecordAppendBatch, RecordAppendDenial, RecordAppendError,
};
use crate::physical_runtime::{
    PhysicalManifestCapacityTransition, PhysicalMutationPreparationOutcome,
    PhysicalMutationPreparationSuccess, PhysicalMutationRequest, PhysicalMutationResourceShape,
    PreparedPhysicalMutation, PreparedPhysicalMutationContext, SealedGeneration,
};

#[path = "sealed_page_carrier.rs"]
mod carrier;

fn damaged() -> RecordAppendError {
    RecordAppendError::Denied(RecordAppendDenial::PublishedLayoutDamaged)
}

impl RecordPublicationDirector {
    /// Prepares the repack of `target` against the current root.
    pub(in crate::physical_runtime) fn prepare_sealed_page_repack(
        &self,
        placement: crate::physical_runtime::AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        target: SealedGeneration,
    ) -> PhysicalMutationPreparationOutcome {
        if let Err(outcome) = self.require_preparation_health() {
            return outcome;
        }
        if !placement.admits(self.format) {
            return map_record_denial(RecordAppendDenial::PlacementFormatMismatch);
        }
        let (root, _) = self.root_owner.snapshot();
        // The WAL member is sized by its batch: one entry per relocated
        // record (the carrier when nothing is live). The build re-reads the
        // same root and must find the same records.
        let batch = match self.repack_payloads(&root, target) {
            Ok(Some(relocated)) => relocated,
            Ok(None) => return map_record_denial(RecordAppendDenial::RewriteSpanNotLive),
            Err(RecordAppendError::Denied(denial)) => return map_record_denial(denial),
            Err(_) => return map_record_denial(RecordAppendDenial::PublishedLayoutDamaged),
        };
        let record_count = u32::try_from(batch.len()).unwrap_or(u32::MAX);
        let batch_bytes = batch.iter().map(|record| record.len() as u64).sum::<u64>();
        let mut digest = Sha256::new();
        digest.update(b"store.physical.sealed-page-repack.v1");
        digest.update(root.generation().to_le_bytes());
        digest.update(target.segment.to_le_bytes());
        digest.update(target.generation.to_le_bytes());
        let digest = digest.finalize().into();
        let group_queue_admission = match self.group_queue_admission_tick() {
            Ok(tick) => tick,
            Err(outcome) => return outcome,
        };
        let admitted = match self.admit_mutation_preparation(
            placement,
            PhysicalManifestCapacityTransition::PreserveCurrent,
            digest,
            request,
            PhysicalMutationOperationFamily::SegmentRewrite,
        ) {
            Ok(admitted) => admitted,
            Err(outcome) => return outcome,
        };
        let PhysicalMutationPreparationAdmission::Prepared(admitted) = admitted else {
            return admitted_terminal(admitted);
        };
        let scratch = batch_bytes + 2 * u64::from(self.format.declaration().page_size().bytes());
        TransitionOutcome::success(PhysicalMutationPreparationSuccess::Prepared(
            PreparedPhysicalMutation::new(
                admitted.admission,
                RecordAppendBatch::from_prepared_record_bytes(batch),
                CanonicalPayloadMaterializationObservation::default(),
                PreparedPhysicalMutationContext {
                    blob_record_kind: None,
                    selected_content_class:
                        worth_store_physical_format::SelectedRecordContentClass::UnknownLegacy,
                    inline_only: false,
                    derived_directory_basis: None,
                    reuse_declaration_basis: None,
                    placement,
                    manifest_capacity_transition:
                        PhysicalManifestCapacityTransition::PreserveCurrent,
                    deadline: admitted.deadline,
                    group_queue_admission,
                    signal_profile: self.signal_profile,
                    durability_policy_basis: self.durability_policy_basis.clone(),
                    resources: PhysicalMutationResourceShape::prepared(record_count, scratch),
                    start: crate::physical_runtime::PhysicalMutationRuntimeOwner::start_port(
                        &self.mutations,
                    )
                    .with_interruption(admitted.interruption),
                    selected_segment_rewrite: false,
                    rewrite_pages: 0,
                    source_root_generation: 0,
                    rewrite_anchor: None,
                },
            )
            .mark_sealed_page_repack(root.generation(), target),
        ))
        .into()
    }

    /// Plans the repack at its source root: re-reads `target`, relocates its
    /// live records (or the carrier when none is live), removes its pages and
    /// charges its file.
    pub(super) fn build_sealed_page_repack(
        &self,
        prepared: &PreparedPhysicalMutation,
        target: SealedGeneration,
    ) -> Result<(PreparedPhysicalDataPlan, PreparedPhysicalRootProjection), RecordAppendError> {
        let (current_root, current_free_space) = self.root_owner.snapshot();
        if current_root.generation() != prepared.source_root_generation() {
            return Err(RecordAppendError::Denied(
                RecordAppendDenial::RewriteSpanNotLive,
            ));
        }
        let page_bytes = u64::from(self.format.declaration().page_size().bytes());
        let scan_allocation = self
            .residency
            .begin_foreground_write_operation(
                std::num::NonZeroU64::new(4 * page_bytes + 64 * 1024).ok_or_else(damaged)?,
            )
            .map_err(|denial| {
                RecordAppendError::Denied(RecordAppendDenial::from_residency(denial))
            })?;
        let mut scan = self
            .scan_sealed_generation(&scan_allocation, &current_root, target)?
            .ok_or(RecordAppendError::Denied(
                RecordAppendDenial::RewriteSpanNotLive,
            ))?;
        let carried = scan.live.is_empty();
        let mut vacated = vec![(target, std::mem::take(&mut scan.pages), scan.file_bytes)];
        let relocated = if carried {
            let carrier::CarriedRelocation {
                relocated,
                vacated: tail,
            } = self
                .carried_relocation(&scan_allocation, &current_root, target)?
                .ok_or(RecordAppendError::Denied(
                    RecordAppendDenial::RewriteSpanNotLive,
                ))?;
            vacated.extend(tail);
            relocated
        } else {
            std::mem::take(&mut scan.live)
        };
        drop(scan_allocation);
        let prepared_batch = prepared.duplicate_prepared_batch();
        if prepared_batch.records.len() != relocated.len()
            || prepared_batch
                .records
                .iter()
                .zip(&relocated)
                .any(|(prepared, relocated)| {
                    !matches!(
                        prepared,
                        crate::physical_runtime::record_serving::publication::batch::RecordAppendInput::Bytes(bytes)
                            if *bytes == relocated.bytes
                    )
                })
        {
            return Err(RecordAppendError::Denied(
                RecordAppendDenial::RewriteSpanNotLive,
            ));
        }
        drop(prepared_batch);
        // Relocated records land on fresh pages of the tail segment (so
        // recovery's allocation order holds), never on a copy of the tail
        // page: appending them after the tail's own records would spill into a
        // second page whose first stays at most half live once the next append
        // supersedes the tail, so every repack would recreate a sparse file.
        let (data, mut root) = self.build_relocation(
            prepared,
            &current_root,
            &current_free_space,
            relocated,
            false,
        )?;
        for (generation, pages, file_bytes) in vacated {
            if pages
                .iter()
                .any(|page| root.segment_updates.contains_key(page))
            {
                return Err(damaged());
            }
            root.segment_removals.extend(pages);
            self.root_owner.note_displaced(
                prepared.mutation_identity(),
                current_root.generation(),
                RetiredArtifact::Segment {
                    segment: generation.segment,
                    generation: generation.generation,
                },
                file_bytes,
            );
        }
        Ok((data, root))
    }

    /// The live payloads a repack of `target` relocates under `root`.
    fn repack_payloads(
        &self,
        root: &worth_store_physical_format::DurablePhysicalRootManifest,
        target: SealedGeneration,
    ) -> Result<Option<Vec<Vec<u8>>>, RecordAppendError> {
        let page_bytes = u64::from(self.format.declaration().page_size().bytes());
        let allocation = self
            .residency
            .begin_operation(
                worth_store_buffer_pool::PhysicalOperationAllocationScope::Maintenance,
                std::num::NonZeroU64::new(4 * page_bytes + 64 * 1024).ok_or_else(damaged)?,
            )
            .map_err(|denial| {
                RecordAppendError::Denied(RecordAppendDenial::from_residency(denial))
            })?;
        let Some(scan) = self.scan_sealed_generation(&allocation, root, target)? else {
            return Ok(None);
        };
        if !scan.live.is_empty() {
            return Ok(Some(
                scan.live.into_iter().map(|record| record.bytes).collect(),
            ));
        }
        Ok(self
            .carried_relocation(&allocation, root, target)?
            .map(|carried| {
                carried
                    .relocated
                    .into_iter()
                    .map(|record| record.bytes)
                    .collect()
            }))
    }

    /// Appends `live` as existing records: same identities and route
    /// metadata, new placements, nothing inserted into the routes. The tail
    /// segment is always reused; the tail page only when `copy_tail_page`.
    fn build_relocation(
        &self,
        prepared: &PreparedPhysicalMutation,
        current_root: &worth_store_physical_format::DurablePhysicalRootManifest,
        current_free_space: &worth_store_physical_format::DurableFreeSpaceManifestHeader,
        live: Vec<crate::physical_runtime::record_serving::planning::batch_placement::MaterializedInlineInput>,
        copy_tail_page: bool,
    ) -> Result<(PreparedPhysicalDataPlan, PreparedPhysicalRootProjection), RecordAppendError> {
        let runtime = self.runtime.upgrade().ok_or(RecordAppendError::Denied(
            RecordAppendDenial::PublicationAuthorityReleased,
        ))?;
        let batch = RecordAppendBatch::from_prepared_record_bytes(
            live.iter().map(|record| record.bytes.clone()).collect(),
        );
        let bytes = append_operation_allocation_bytes(
            self.format,
            prepared.placement(),
            &batch,
            None,
            true,
        );
        drop(batch);
        let allocation = self
            .residency
            .begin_foreground_write_operation(std::num::NonZeroU64::new(bytes).ok_or_else(damaged)?)
            .map_err(|denial| {
                RecordAppendError::Denied(RecordAppendDenial::from_residency(denial))
            })?;
        let classified = ClassifiedBatch::relocated(live);
        let shape = classified.identity_reservation_shape()?;
        let mut frontier = self
            .preparation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .allocation_frontier
            .reserve(shape.segments(), shape.pages(), shape.extents())
            .ok_or(RecordAppendError::Denied(
                RecordAppendDenial::PhysicalIdentityExhausted,
            ))?;
        let arena_owner =
            self.arena_allocation_owner(&allocation, prepared.placement(), current_free_space)?;
        let payload = prepare_payload_plan(
            PlacementPlanningContext {
                arena_owner,
                released_control_placement: None,
                allocation: &allocation,
                media: runtime.executor.record_serving_media(),
                format: self.format,
                access: self.access,
                current_root,
                current_free_space,
                frontier: &mut frontier,
                placement: prepared.placement(),
                residency: self.residency.clone(),
            },
            classified,
            true,
            copy_tail_page,
        )?;
        let (data, mut root) = materialize_durable_data(
            payload,
            self.format,
            std::num::NonZeroU64::new(bytes).ok_or_else(damaged)?,
            prepared.manifest_capacity_transition(),
        )?;
        // Every relocated identity is already routed by the source root.
        root.inserted_records = 0;
        for (artifact, growth_bytes) in data.retained_growth() {
            self.root_owner
                .hold_rewrite_candidate(prepared.mutation_identity(), artifact, growth_bytes)
                .map_err(|()| RecordAppendError::Denied(RecordAppendDenial::RetentionPressure))?;
        }
        Ok((data, root))
    }
}
