use std::num::{NonZeroU64, NonZeroUsize};

use worth_proof::NonEmpty;
use worth_store_buffer_pool::PhysicalResidencyPool;
use worth_store_physical_format::{
    DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest, RecordArtifactFile,
};

use crate::physical_runtime::{
    durability::{
        CommittedRootDelta, CommittedRootInstallation, CommittedRootMembers,
        PhysicalRootPublicationIdentity,
    },
    record_serving::{
        planning::{
            merge_settled_root_projections,
            rebased_root::{project_settled_root, RootRebaseContext},
        },
        publication::RootSelectionTail,
        residency::frame_ports::{
            CandidateFrame, CandidateFrameCoordinate, CandidateFrameDeclaration,
            CandidateFrameRole, CandidateFrameSet,
        },
        StagedCandidateFrame,
    },
    recovery::replay_wal::RedoMember,
    AdmittedRecordPlacementPolicy, CompletedPhysicalMutationFact, PhysicalDurabilityGroupBasis,
    RecordAppendObservation, RecoveryFailureKind, RecoveryMediaReason,
    RecoveryReplayReason as Replay,
};

use super::{
    committed_publication::CommittedPublicationFailure,
    committed_staging::{discard, stage_root_frames},
    RecordPublicationDirector,
};
use crate::physical_runtime::integrity::CarriedManifestFrames;

mod projection;
mod staging_failure;
use staging_failure::{
    append, append_denial, arena as arena_failure, settlement, stage_frame, StagingFailure,
};

pub(in crate::physical_runtime) struct AppliedWal {
    pub(in crate::physical_runtime) frames: u64,
    pub(in crate::physical_runtime) bytes: u64,
}

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn recovery_copy_arenas(
        &self,
    ) -> std::collections::BTreeSet<u64> {
        self.wal
            .recovered_copy_obligations()
            .into_iter()
            .map(|obligation| {
                obligation
                    .intent()
                    .destination()
                    .arena_range()
                    .arena()
                    .get()
            })
            .collect()
    }

    pub(in crate::physical_runtime) fn recovery_base(
        &self,
    ) -> (DurablePhysicalRootManifest, DurableFreeSpaceManifestHeader) {
        self.root_owner.snapshot()
    }

    pub(in crate::physical_runtime) fn stage_recovered_wal(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        members: Vec<RedoMember>,
        checkpoint_cutoff: Option<u64>,
    ) -> Result<AppliedWal, RecoveryFailureKind> {
        let frames = members.len() as u64;
        let mut bytes = 0;
        for group in members.chunk_by(|left, right| {
            left.binding.group().group_identity() == right.binding.group().group_identity()
        }) {
            let first = &group[0];
            let group_bytes = group.iter().map(|member| member.encoded_bytes).sum();
            self.stage_recovered_group(placement, group, group_bytes)
                .map_err(|failure| failure.report(first))?;
            bytes += group_bytes;
            for member in group {
                let fact = CompletedPhysicalMutationFact::from_persisted_terminal(
                    &member.binding,
                    member
                        .projection
                        .frames()
                        .map_or(0, |frames| frames.len() as u32),
                    member.projection.source_root_generation() + 1,
                    member
                        .projection
                        .record_identities()
                        .to_vec()
                        .into_boxed_slice(),
                    RecordAppendObservation::unobserved_recovery(),
                );
                // This registry belongs to the unpublished runtime. A denial
                // here drops the staged root before recovery touches media.
                self.idempotency
                    .settle_recovered_completion(&member.binding, fact, checkpoint_cutoff)
                    .map_err(|denial| settlement(denial).report(member))?;
            }
        }
        let (_, free) = self.root_owner.snapshot();
        self.preparation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .allocation_frontier =
            crate::physical_runtime::record_serving::RecordAllocationFrontier::new(&free);
        Ok(AppliedWal { frames, bytes })
    }

    fn stage_recovered_group(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        group: &[RedoMember],
        wal_bytes: u64,
    ) -> Result<(), StagingFailure> {
        let (base, current_free_space) = self.root_owner.snapshot();
        let first = &group[0];
        let placement = placement
            .with_reopened_manifest_capacity(
                first.projection.root_state().successor_manifest_capacity(),
            )
            .ok_or(Replay::ManifestCapacity)?;
        let runtime = self
            .runtime
            .upgrade()
            .ok_or(StagingFailure::Media(RecoveryMediaReason::RuntimeReleased))?;
        let projected = group
            .iter()
            .map(|member| projection::reconstruct(member, &base, placement))
            .collect::<Result<Vec<_>, _>>()?;
        let projected = NonEmpty::try_from_vec(projected).map_err(|_| Replay::EmptyGroup)?;
        let (mut prepared, allocation_bytes) = merge_settled_root_projections(projected)
            .map_err(|(_, failure)| Replay::GroupProjection(failure.cause()))?
            .into_parts();
        let allocation = self
            .residency
            .begin_foreground_write_operation(allocation_bytes)
            .map_err(StagingFailure::Residency)?;
        if prepared.placements.values().any(|placement| {
            matches!(
                placement,
                worth_store_physical_format::CurrentPhysicalRecordPlacement::Extent(_)
            )
        }) {
            let arena = self
                .arena_allocation_owner(&allocation, placement, &current_free_space)
                .map_err(|failure| append(Replay::ArenaReservation, failure))?;
            for placed in prepared.placements.values() {
                if let worth_store_physical_format::CurrentPhysicalRecordPlacement::Extent(placed) =
                    placed
                {
                    prepared.arena_reservations.push(
                        crate::physical_runtime::record_serving::arena::ArenaReservation::restore(
                            &arena,
                            placed.arena_range(),
                        )
                        .map_err(arena_failure)?,
                    );
                }
            }
        }
        let candidate = super::super::append::next_nonzero_random()
            .map_err(|_| StagingFailure::Media(RecoveryMediaReason::IdentityEntropyUnavailable))?;
        let capacity_transition = prepared.manifest_capacity_transition;
        let basis = PhysicalDurabilityGroupBasis::reopened(&first.binding, wal_bytes);
        let identity = PhysicalRootPublicationIdentity::from_settled_group(
            self.durability.store_identity(),
            self.durability.runtime_identity(),
            self.durability.policy_identity(),
            basis,
            base.generation(),
            candidate,
        )
        .ok_or(Replay::PublicationIdentity)?;
        let transition = self
            .root_owner
            .begin_committed_group(identity, base.clone())
            .map_err(|_| Replay::BeginRoot)?;
        let (mut plan, free_space) = project_settled_root(
            prepared,
            RootRebaseContext {
                allocation: &allocation,
                media: runtime.executor.record_serving_media(),
                residency: self.residency.clone(),
                format: self.format,
                access: self.access,
                current_root: &base,
                current_free_space: &current_free_space,
                placement,
                capacity_transition,
            },
            RecordArtifactFile::CatalogCandidate {
                publication: candidate,
            },
        )
        .map_err(|(_, failure)| append(Replay::BuildSuccessor, failure))?;
        let tail = RootSelectionTail::new(
            self.durability.store_identity(),
            self.format.declaration(),
            plan.candidate,
            plan.generation,
        )
        .ok_or(Replay::SelectionTail)?;
        let metadata_bytes = plan.routing_metadata_bytes;
        let frame_set = plan
            .committed_root_frame_set()
            .map_err(|failure| append_denial(Replay::RootFrameSet, failure))?;
        self.residency.discard_recovery_candidate_frames(&frame_set);
        let mut frames = self.stage_recovery_data(group, plan.generation)?;
        let (root_frames, carried) = match (|| {
            let mut session = self
                .residency
                .begin_candidate_publication(&allocation, frame_set)
                .map_err(|failure| append_denial(Replay::ManifestFrames, failure))?;
            let (frames, carried) =
                stage_root_frames(&mut plan, &mut session).map_err(|()| Replay::ManifestFrames)?;
            if session.require_complete().is_err() {
                return Err(discard(frames, Replay::ManifestFrames.into()));
            }
            Ok((frames, carried))
        })() {
            Ok(staged) => staged,
            Err(failure) => return Err(discard(frames, failure)),
        };
        frames.extend(root_frames);
        self.residency
            .carry_manifest_frames(CarriedManifestFrames::from_staged(carried));
        let mut allocations = Vec::new();
        for reservation in plan.arena_reservations {
            allocations.push(reservation.unreached_allocation());
            reservation.publish();
        }
        let members = CommittedRootMembers::Recovered {
            start: first.binding.member().lsn_range().start().get(),
            end: group
                .last()
                .ok_or(Replay::EmptyGroup)?
                .binding
                .member()
                .lsn_range()
                .end_exclusive()
                .get(),
            wal_bytes,
        };
        self.root_owner
            .install_committed_root(CommittedRootInstallation {
                delta: CommittedRootDelta {
                    identity,
                    group: basis,
                    members,
                    source_root: base,
                    root: plan.manifest,
                    metadata_bytes,
                    allocations,
                    frames,
                    tail,
                },
                free_space,
                transition,
            })
            .map_err(|(installation, _)| {
                discard(installation.delta.frames, Replay::InstallSuccessor.into())
            })
    }

    fn stage_recovery_data(
        &self,
        group: &[RedoMember],
        generation: u64,
    ) -> Result<Vec<StagedCandidateFrame>, StagingFailure> {
        let mut inputs = Vec::new();
        let mut declarations = Vec::new();
        for member in group {
            for frame in member
                .projection
                .frames()
                .ok_or(Replay::CopySourceRequired)?
            {
                let target = frame.coordinate();
                let coordinate = CandidateFrameCoordinate::new(target.artifact(), target.offset());
                let role = match target.artifact() {
                    RecordArtifactFile::Segment { .. } => CandidateFrameRole::InlinePage,
                    RecordArtifactFile::ExtentArena { .. } => CandidateFrameRole::ExtentChunk,
                    _ => return Err(Replay::InvalidDataTarget.into()),
                };
                let declaration = CandidateFrameDeclaration::new(role, coordinate, target.length())
                    .ok_or(Replay::InvalidDataDeclaration)?;
                inputs.push((role, coordinate, frame.bytes()));
                declarations.push(declaration);
            }
        }
        let Some(count) = NonZeroUsize::new(declarations.len()) else {
            return Ok(Vec::new());
        };
        let set =
            CandidateFrameSet::new(generation, declarations).ok_or(Replay::InvalidFrameSet)?;
        let bytes = PhysicalResidencyPool::candidate_batch_operation_bytes(count)
            .and_then(|metadata| metadata.get().checked_add(set.total_frame_bytes()))
            .and_then(NonZeroU64::new)
            .ok_or(Replay::FrameBudgetOverflow)?;
        let allocation = self
            .residency
            .begin_foreground_write_operation(bytes)
            .map_err(StagingFailure::Residency)?;
        let mut session = self
            .residency
            .begin_candidate_publication(&allocation, set)
            .map_err(|failure| append_denial(Replay::InvalidFrameSet, failure))?;
        let mut frames = Vec::new();
        for (role, coordinate, frame) in inputs {
            match session.stage_frame(CandidateFrame::new(role, coordinate, frame.to_vec())) {
                Ok(frame) => frames.push(frame),
                Err(failure) => return Err(discard(frames, stage_frame(failure))),
            }
        }
        if session.require_complete().is_err() {
            return Err(discard(frames, Replay::IncompleteData.into()));
        }
        Ok(frames)
    }
}

impl From<CommittedPublicationFailure> for crate::physical_runtime::RecoveryPublicationReason {
    fn from(failure: CommittedPublicationFailure) -> Self {
        match failure {
            CommittedPublicationFailure::EarlierCollapseStopped => Self::EarlierCollapseStopped,
            CommittedPublicationFailure::WalFlush => Self::WalFlush,
            CommittedPublicationFailure::FrameWriteback => Self::FrameWriteback,
            CommittedPublicationFailure::ArtifactSynchronization => Self::ArtifactSynchronization,
            CommittedPublicationFailure::CatalogReplacement => Self::CatalogReplacement,
            CommittedPublicationFailure::NamespaceSynchronization => Self::NamespaceSynchronization,
            CommittedPublicationFailure::SuccessorLineage => Self::SuccessorLineage,
        }
    }
}
