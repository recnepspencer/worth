use crate::physical_runtime::record_serving::residency::artifact_tree::PhysicalRecordArtifactTree;
use worth_store_physical_backend::QualifiedFilesystemMedia;
use worth_store_physical_format::BlobRecordKind;

use super::super::RecordPublicationDirector;
use super::failure_outcome::{
    classify_dispatch_failure, map_canonical_failure, map_writeback_failure, pressure_basis,
    DispatchFailure,
};
use crate::physical_runtime::record_serving::residency::candidate_frame_residency::{
    CandidateFrame, CandidateFrameCoordinate, CandidateFrameWriteCompletion,
    StoreCandidateFramePublicationSession,
};
use crate::physical_runtime::record_serving::residency::publication_artifacts::PublicationRecordArtifacts;
use crate::physical_runtime::{
    DataDispatchedPhysicalMutation, IndeterminatePhysicalDataDispatch,
    PhysicalDataDispatchFailureCause, PhysicalDataDispatchOutcome, PhysicalDataEffectSettlement,
    PhysicalRecordPressureBasis, RecordPublicationStage, WalDurablePhysicalMutation,
};

pub(super) struct DurableFrameDispatch<'director, 'media> {
    director: &'director RecordPublicationDirector,
    store_basis: PhysicalRecordPressureBasis,
    media: &'media QualifiedFilesystemMedia,
}

impl<'director, 'media> DurableFrameDispatch<'director, 'media> {
    pub(super) fn new(
        director: &'director RecordPublicationDirector,
        store_basis: PhysicalRecordPressureBasis,
        media: &'media QualifiedFilesystemMedia,
    ) -> Self {
        Self {
            director,
            store_basis,
            media,
        }
    }

    pub(super) fn execute(
        self,
        mut durable: WalDurablePhysicalMutation,
        mut residency: StoreCandidateFramePublicationSession<'_>,
    ) -> PhysicalDataDispatchOutcome {
        let mut effects = durable.take_completed_data_prefix();
        let completed = effects.len();
        let artifacts = PublicationRecordArtifacts::new(&self.director.roots.mutation);
        let artifacts = artifacts.for_allocations(&durable.root_projection().arena_reservations);
        let blob_record_kind = durable.blob_record_kind();
        let mut completed_writebacks = 0_u64;
        let mut completed_arena_frames = durable
            .data_frames()
            .expect("frame dispatch excludes typed source-copy adoption")
            .iter()
            .take(completed)
            .filter(|frame| {
                matches!(
                    frame.basis().target().coordinate().artifact(),
                    worth_store_physical_format::RecordArtifactFile::ExtentArena { .. }
                )
            })
            .count() as u64;
        for frame in durable
            .data_frames()
            .expect("frame dispatch excludes typed source-copy adoption")
            .iter()
            .skip(completed)
        {
            let effect = match self.dispatch_frame(
                &artifacts,
                &mut residency,
                frame,
                blob_record_kind,
                &mut completed_writebacks,
                &mut completed_arena_frames,
            ) {
                Ok(effect) => effect,
                Err(failure) => {
                    drop(residency);
                    return classify_dispatch_failure(durable, effects, failure);
                }
            };
            effects.push(effect);
            self.director.roots.mutations.reach_checkpoint(
                crate::physical_runtime::durability::PhysicalMutationCheckpoint::AfterDataFrameSettlement,
            );
        }
        if let Err(violation) = residency.require_complete() {
            return PhysicalDataDispatchOutcome::Indeterminate(
                IndeterminatePhysicalDataDispatch::new(
                    durable,
                    effects,
                    PhysicalDataDispatchFailureCause::CandidateFrameContract(violation),
                ),
            );
        }
        // Only a rewrite's candidates are read back; ordinary appends keep
        // their residency-accounted path even after a rewrite set the root's
        // maintenance protocol.
        if durable.carries_rewrite()
            && !candidates_read_back_exactly(
                self.media,
                durable
                    .data_frames()
                    .expect("frame dispatch excludes source-copy adoption"),
            )
        {
            return PhysicalDataDispatchOutcome::Indeterminate(
                IndeterminatePhysicalDataDispatch::new(
                    durable,
                    effects,
                    PhysicalDataDispatchFailureCause::CandidateReadBackMismatch,
                ),
            );
        }
        PhysicalDataDispatchOutcome::Dispatched(DataDispatchedPhysicalMutation::new(
            durable, effects,
        ))
    }

    fn dispatch_frame(
        &self,
        artifacts: &PublicationRecordArtifacts<'_>,
        residency: &mut StoreCandidateFramePublicationSession<'_>,
        frame: &crate::physical_runtime::durability::WalBoundPhysicalDataFrame,
        blob_record_kind: Option<BlobRecordKind>,
        completed_writebacks: &mut u64,
        completed_arena_frames: &mut u64,
    ) -> Result<PhysicalDataEffectSettlement, DispatchFailure> {
        let basis = frame.basis().clone();
        let target = basis.target();
        let coordinate = target.coordinate();
        let candidate = CandidateFrame::new(
            super::candidate_role(target.kind()),
            CandidateFrameCoordinate::new(coordinate.artifact(), coordinate.offset()),
            frame.bytes().to_vec(),
        );
        let pressure_basis = pressure_basis(
            self.director.roots.durability.store_identity(),
            candidate.coordinate(),
            coordinate.length(),
        )
        .unwrap_or(self.store_basis);
        let existing_artifact = coordinate.offset() != 0
            && !matches!(
                coordinate.artifact(),
                worth_store_physical_format::RecordArtifactFile::ExtentArena { .. }
            );
        let arena_artifact = matches!(
            coordinate.artifact(),
            worth_store_physical_format::RecordArtifactFile::ExtentArena { .. }
        );
        let completion = {
            let mut after_admission_before_effect = || {
                // The first existing-artifact writeback is the backend gate's
                // target. Pause the next admitted claim so the backend gate
                // can be released before the competing mutation is admitted.
                if existing_artifact && *completed_writebacks != 0 {
                    self.director.roots.mutations.reach_checkpoint(
                        crate::physical_runtime::durability::PhysicalMutationCheckpoint::
                            AfterWritebackAdmissionBeforeEffect,
                    );
                } else if arena_artifact && *completed_arena_frames != 0 {
                    self.director.roots.mutations.reach_checkpoint(
                        crate::physical_runtime::durability::PhysicalMutationCheckpoint::
                            AfterArenaWriteAdmissionBeforeEffect,
                    );
                }
            };
            self.write_candidate(
                artifacts,
                residency,
                candidate,
                coordinate,
                pressure_basis,
                blob_record_kind,
                &mut after_admission_before_effect,
            )?
        };
        if existing_artifact {
            *completed_writebacks = completed_writebacks.saturating_add(1);
        }
        if arena_artifact {
            *completed_arena_frames = completed_arena_frames.saturating_add(1);
        }
        let effect = completion.effect().ok_or({
            DispatchFailure::Uncertain(PhysicalDataDispatchFailureCause::MissingEffectSettlement)
        })?;
        Ok(PhysicalDataEffectSettlement::from_candidate(basis, effect))
    }

    fn write_candidate(
        &self,
        artifacts: &PublicationRecordArtifacts<'_>,
        residency: &mut StoreCandidateFramePublicationSession<'_>,
        candidate: CandidateFrame,
        coordinate: worth_store_physical_format::RecordFrameCoordinate,
        pressure_basis: PhysicalRecordPressureBasis,
        blob_record_kind: Option<BlobRecordKind>,
        after_admission_before_effect: &mut dyn FnMut(),
    ) -> Result<CandidateFrameWriteCompletion, DispatchFailure> {
        if matches!(
            blob_record_kind,
            Some(
                BlobRecordKind::DropSetManifest
                    | BlobRecordKind::DropSetManifestV2
                    | BlobRecordKind::DropSetManifestV3
                    | BlobRecordKind::OriginalDropReserved
                    | BlobRecordKind::ReclaimDescriptor
                    | BlobRecordKind::ReclaimDescriptorV2
                    | BlobRecordKind::ReclaimDescriptorV3
            )
        ) && matches!(
            coordinate.artifact(),
            worth_store_physical_format::RecordArtifactFile::ExtentArena { .. }
        ) {
            artifacts
                .write_blob_reclaim_candidate(residency, candidate, after_admission_before_effect)
                .map_err(|failure| {
                    map_canonical_failure(failure, self.director.roots.generation, pressure_basis)
                })
        } else if matches!(
            blob_record_kind,
            Some(BlobRecordKind::Chunk | BlobRecordKind::TreeNode)
        ) && matches!(
            coordinate.artifact(),
            worth_store_physical_format::RecordArtifactFile::ExtentArena { .. }
        ) {
            artifacts
                .write_blob_ingest_candidate(residency, candidate, after_admission_before_effect)
                .map_err(|failure| {
                    map_canonical_failure(failure, self.director.roots.generation, pressure_basis)
                })
        } else if coordinate.offset() == 0
            || matches!(
                coordinate.artifact(),
                worth_store_physical_format::RecordArtifactFile::ExtentArena { .. }
            )
        {
            artifacts
                .write_new_candidate(
                    RecordPublicationStage::CandidateDataWrite,
                    residency,
                    candidate,
                    after_admission_before_effect,
                )
                .map_err(|failure| {
                    map_canonical_failure(failure, self.director.roots.generation, pressure_basis)
                })
        } else {
            artifacts
                .write_existing_artifact_candidate_with_pause(
                    residency,
                    candidate,
                    self.director.roots.residency.writeback(),
                    after_admission_before_effect,
                )
                .map_err(|failure| {
                    map_writeback_failure(failure, self.director.roots.generation, pressure_basis)
                })
        }
    }
}

/// Reads every maintenance candidate back from media, bypassing residency, and
/// compares it with the exact WAL-bound bytes before any root can name it.
/// A candidate that cannot be read, or reads differently, is never published.
fn candidates_read_back_exactly(
    media: &QualifiedFilesystemMedia,
    frames: &[crate::physical_runtime::durability::WalBoundPhysicalDataFrame],
) -> bool {
    let tree = PhysicalRecordArtifactTree::new(media);
    frames.iter().all(|frame| {
        let coordinate = frame.basis().target().coordinate();
        let expected = frame.bytes();
        let mut observed = Vec::new();
        if observed.try_reserve_exact(expected.len()).is_err() {
            return false;
        }
        observed.resize(expected.len(), 0);
        tree.read_exact_at(coordinate.artifact(), coordinate.offset(), &mut observed)
            .is_ok()
            && observed == expected
    })
}
