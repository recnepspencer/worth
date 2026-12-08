use std::collections::BTreeMap;
use std::num::NonZeroU64;

use sha2::{Digest, Sha256};
use worth_proof::TransitionOutcome;
use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurableExtentManifest, DurableExtentRecordPlacement,
    DurablePhysicalRootManifest, ExtentArenaFrameLayout, PersistedRecordIdentity,
    PhysicalExtentArenaRewrite, PhysicalGeneration, PhysicalGenerationAuthority,
    PhysicalRewriteRedo, RecordArtifactFile, RecordFrameCoordinate,
};

use super::super::durable_preparation::{map_record_denial, MaintenancePayload};
use super::super::RecordPublicationDirector;
use super::selected_segment_rewrite::{damaged, record_identity_bytes};
use crate::physical_runtime::durability::{
    PhysicalMutationOperationFamily, PreparedPhysicalDataPlan, RetiredArtifact,
};
use crate::physical_runtime::record_serving::access::extent_rewrite_source::{
    load_extent_rewrite_source, ExtentRewriteSourceRequest,
};
use crate::physical_runtime::record_serving::arena::ArenaReservation;
use crate::physical_runtime::record_serving::publication::append_observation::PublicationObservation;
use crate::physical_runtime::record_serving::{
    PreparedPhysicalRootProjection, RecordAppendDenial, RecordAppendError,
};
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalManifestCapacityTransition,
    PhysicalMutationPreparationOutcome, PhysicalMutationPreparationSuccess,
    PhysicalMutationRequest, PreparedPhysicalMutation,
};

/// The largest extent payload one copy-on-write rewrite may select.
const MAXIMUM_EXTENT_REWRITE_BYTES: u64 = 256 * 1024;

mod frames;
mod source;

pub(super) use source::current_extent_source;
use source::extent_rewrite_basis_digest;

pub(in super::super) struct ExtentRewritePlan {
    pub(in super::super) source_root_generation: u64,
    pub(in super::super) placement: crate::physical_runtime::AdmittedRecordPlacementPolicy,
    pub(in super::super) capacity_transition:
        crate::physical_runtime::PhysicalManifestCapacityTransition,
    pub(in super::super) mutation: crate::physical_runtime::PhysicalMutationIdentity,
    pub(in super::super) fingerprint: [u8; 32],
    pub(in super::super) destination: Option<PhysicalExtentArenaRewrite>,
}

impl RecordPublicationDirector {
    pub(in super::super) fn prepare_extent_record_rewrite(
        &self,
        placement: crate::physical_runtime::AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        record: PersistedRecordIdentity,
    ) -> PhysicalMutationPreparationOutcome {
        self.prepare_extent_rewrite_request(placement, request, record, false)
    }

    pub(in super::super) fn prepare_extent_copy_request(
        &self,
        placement: crate::physical_runtime::AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        record: PersistedRecordIdentity,
    ) -> PhysicalMutationPreparationOutcome {
        self.prepare_extent_rewrite_request(placement, request, record, true)
    }

    fn prepare_extent_rewrite_request(
        &self,
        placement: crate::physical_runtime::AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        record: PersistedRecordIdentity,
        streaming: bool,
    ) -> PhysicalMutationPreparationOutcome {
        if let Err(outcome) = self.require_preparation_health() {
            return outcome;
        }
        if !placement.admits(self.roots.format) {
            return map_record_denial(RecordAppendDenial::PlacementFormatMismatch);
        }
        let (root, _) = self.roots.root_owner.snapshot();
        let source = match current_extent_source(&self.roots, &root, record) {
            Ok(source) => source,
            Err(RecordAppendError::Denied(denial)) => return map_record_denial(denial),
            Err(_) => return map_record_denial(RecordAppendDenial::PublishedLayoutDamaged),
        };
        if !streaming && source.payload_bytes() > MAXIMUM_EXTENT_REWRITE_BYTES {
            return map_record_denial(RecordAppendDenial::PhysicalPressure);
        }
        let digest = extent_rewrite_basis_digest(source);
        let page_bytes = u64::from(self.roots.format.declaration().page_size().bytes());
        let bytes = if streaming {
            page_bytes * 3
        } else {
            source.payload_bytes().max(page_bytes)
        };
        let prepared = match self.prepare_maintenance_member(
            placement,
            request,
            digest,
            PhysicalMutationOperationFamily::ExtentRewrite,
            MaintenancePayload::Rewrite { bytes },
        ) {
            Ok(prepared) => prepared,
            Err(outcome) => return outcome,
        };
        TransitionOutcome::success(PhysicalMutationPreparationSuccess::Prepared(
            prepared.mark_extent_record_rewrite(root.generation(), source),
        ))
        .into()
    }

    pub(in super::super) fn build_extent_record_rewrite(
        &self,
        prepared: &PreparedPhysicalMutation,
        prepared_source: DurableExtentRecordPlacement,
    ) -> Result<(PreparedPhysicalDataPlan, PreparedPhysicalRootProjection), RecordAppendError> {
        self.build_extent_rewrite(
            ExtentRewritePlan {
                source_root_generation: prepared.source_root_generation(),
                placement: prepared.placement(),
                capacity_transition: prepared.manifest_capacity_transition(),
                mutation: prepared.mutation_identity(),
                fingerprint: prepared.request_fingerprint().bytes(),
                destination: None,
            },
            prepared_source,
        )
    }

    pub(in super::super) fn build_extent_rewrite(
        &self,
        plan: ExtentRewritePlan,
        prepared_source: DurableExtentRecordPlacement,
    ) -> Result<(PreparedPhysicalDataPlan, PreparedPhysicalRootProjection), RecordAppendError> {
        let (current_root, current_free_space) = self.roots.root_owner.snapshot();
        if current_root.generation() != plan.source_root_generation {
            return Err(damaged());
        }
        // The prepared placement is only a claim; the current root must still
        // name exactly that extent generation.
        let source = current_extent_source(&self.roots, &current_root, prepared_source.record())?;
        if source != prepared_source || source.payload_bytes() > MAXIMUM_EXTENT_REWRITE_BYTES {
            return Err(damaged());
        }
        if worth_store_physical_format::arena_tier_at_epoch(
            current_free_space.tier_epoch_start(),
            source.arena_range().arena(),
        ) != source.tier_class()
        {
            return Err(damaged());
        }
        let format = self.roots.format.declaration();
        let page_bytes = u64::from(format.page_size().bytes());
        let allocation_bytes = NonZeroU64::new(page_bytes.saturating_mul(2)).ok_or_else(damaged)?;
        let allocation = self
            .roots
            .residency
            .begin_foreground_write_operation(allocation_bytes)
            .map_err(|denial| {
                RecordAppendError::Denied(RecordAppendDenial::from_residency(denial))
            })?;
        let loaded = load_extent_rewrite_source(
            ExtentRewriteSourceRequest {
                residency: self.roots.residency.clone(),
                store: self.roots.durability.store_identity(),
                format: self.roots.format,
                generation: self.roots.generation,
                allocation: &allocation,
            },
            source,
        )
        .map_err(|()| damaged())?;
        let destination_generation =
            source
                .extent_generation()
                .checked_add(1)
                .ok_or(RecordAppendError::Denied(
                    RecordAppendDenial::PhysicalIdentityExhausted,
                ))?;
        let destination_cell = PhysicalGenerationAuthority::for_canonical_physical_format()
            .record_extent_cell(source.extent())
            .with_extent_generation(
                PhysicalGeneration::from_raw(destination_generation).map_err(|_| damaged())?,
            );
        let arena_owner =
            self.roots
                .arena_allocation_owner(&allocation, plan.placement, &current_free_space)?;
        let alignment = arena_owner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .alignment();
        let layout = ExtentArenaFrameLayout::new(format, alignment).ok_or_else(damaged)?;
        let length = layout
            .allocated_bytes(loaded.manifest.chunk_count())
            .ok_or_else(damaged)?;
        let reservation = match plan.destination {
            None => ArenaReservation::reserve_in_tier(&arena_owner, length, source.tier_class())
                .map_err(|_| RecordAppendError::Denied(RecordAppendDenial::PhysicalPressure)),
            Some(geometry) => {
                let range = geometry.destination();
                if range.length() != length
                    || geometry.source() != source.arena_range()
                    || geometry.alignment() != alignment
                {
                    return Err(damaged());
                }
                ArenaReservation::restore(&arena_owner, range).map_err(|denial| {
                    RecordAppendError::Denied(RecordAppendDenial::ArenaAllocationUnavailable(
                        denial,
                    ))
                })
            }
        }?;
        let destination_range = reservation.range();
        let manifest = DurableExtentManifest::new(
            format,
            source.record(),
            destination_cell,
            loaded.manifest.logical_bytes(),
            format.page_size().bytes(),
            loaded.manifest.chunk_count(),
            alignment,
        )
        .ok_or_else(damaged)?;
        let destination = RecordArtifactFile::ExtentArena {
            arena: destination_range.arena().get(),
        };
        let (frames, written_bytes) =
            self.encode_extent_frames(&manifest, destination, destination_range, &loaded.payload)?;
        let resulting_root =
            current_root
                .generation()
                .checked_add(1)
                .ok_or(RecordAppendError::Denied(
                    RecordAppendDenial::RootGenerationExhausted,
                ))?;
        let rewrite = PhysicalRewriteRedo::new(
            plan.fingerprint,
            [0; 32],
            current_root.generation(),
            source.extent_generation(),
            0,
            u32::try_from(loaded.payload.len()).map_err(|_| damaged())?,
            Sha256::digest(&loaded.payload).into(),
            destination_generation,
            0,
            0,
            record_identity_bytes(source.record()),
            source.extent().get(),
            source.extent().get(),
            resulting_root,
        )
        .ok_or_else(damaged)?
        .with_extent_arena(
            PhysicalExtentArenaRewrite::new(source.arena_range(), destination_range, alignment)
                .ok_or_else(damaged)?,
        )
        .ok_or_else(damaged)?;
        let manifest_bytes = manifest.encode(format);
        self.roots
            .root_owner
            .hold_rewrite_candidate(
                plan.mutation,
                destination,
                written_bytes.saturating_add(manifest_bytes.len() as u64),
            )
            .map_err(|()| RecordAppendError::Denied(RecordAppendDenial::RetentionPressure))?;
        // One record owns an extent, so the successor always leaves the whole
        // source generation unreachable from the resulting root.
        self.roots.root_owner.note_displaced(
            plan.mutation,
            current_root.generation(),
            RetiredArtifact::Extent {
                extent: source.extent().get(),
                generation: source.extent_generation(),
                range: source.arena_range(),
            },
            loaded.artifact_bytes,
        );
        let placement = DurableExtentRecordPlacement::new_selected(
            source.record(),
            destination_cell,
            source.payload_bytes(),
            destination_range,
            source.route_metadata(),
        )
        .ok_or_else(damaged)?;
        let frame_count = frames.len() as u64;
        let data = PreparedPhysicalDataPlan::new(frames, 1)
            .map_err(|_| damaged())?
            .with_rewrite(rewrite);
        let payload_manifest = (
            RecordFrameCoordinate::new(
                destination,
                destination_range.offset(),
                manifest_bytes.len() as u32,
            )
            .ok_or_else(damaged)?,
            manifest_bytes,
        );
        let root = ExtentReplacement {
            source_root: current_root,
            placement: plan.placement,
            capacity_transition: plan.capacity_transition,
            reservation,
            allocation_bytes,
            destination: placement,
            copies: frame_count,
            page_bytes,
            payload_manifest: Some(payload_manifest),
        }
        .project();
        Ok((data, root))
    }
}

/// The single-record replacement shared by rewrites and settled copy adoption.
pub(super) struct ExtentReplacement {
    pub(super) source_root: DurablePhysicalRootManifest,
    pub(super) placement: AdmittedRecordPlacementPolicy,
    pub(super) capacity_transition: PhysicalManifestCapacityTransition,
    pub(super) reservation: ArenaReservation,
    pub(super) allocation_bytes: NonZeroU64,
    pub(super) destination: DurableExtentRecordPlacement,
    pub(super) copies: u64,
    pub(super) page_bytes: u64,
    pub(super) payload_manifest: Option<(RecordFrameCoordinate, Vec<u8>)>,
}

impl ExtentReplacement {
    pub(super) fn project(self) -> PreparedPhysicalRootProjection {
        let record = self.destination.record();
        let bytes = self.destination.payload_bytes();
        PreparedPhysicalRootProjection {
            derived_updates: Default::default(),
            release_head_effect: None,
            arena_reservations: vec![self.reservation],
            root_publication_allocation_bytes: self.allocation_bytes,
            source_root: self.source_root,
            blob_reuse_source_fence: false,
            manifest_capacity_transition: self.capacity_transition,
            placement: self.placement,
            records: vec![record],
            drop_records: Default::default(),
            inserted_records: 0,
            placements: [(
                record,
                CurrentPhysicalRecordPlacement::Extent(self.destination),
            )]
            .into(),
            retired_inline_witnesses: BTreeMap::new(),
            segment_updates: BTreeMap::new(),
            segment_removals: Default::default(),
            inline_allocations: Vec::new(),
            // None inherits the inline tail, which extent replacement leaves alone.
            last_inline_record: None,
            last_inline_segment: None,
            requires_maintenance_protocol: true,
            observation: PublicationObservation {
                records: 1,
                logical_bytes: bytes,
                extent_artifacts: 1,
                transfer_count: self.copies,
                peak_transfer_width: self.page_bytes,
                explicit_copy_count: self.copies,
                copied_bytes: bytes,
                peak_scratch_bytes: self.page_bytes,
                manifest_blocks_read: u64::from(self.payload_manifest.is_some()),
                ..Default::default()
            },
            payload_manifests: self.payload_manifest.into_iter().collect(),
        }
    }
}
