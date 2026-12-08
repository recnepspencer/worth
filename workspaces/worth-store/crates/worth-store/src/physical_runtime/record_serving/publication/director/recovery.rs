use worth_store_physical_format::{
    DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest, RecordArtifactFile,
    RecordFrameCoordinate,
};

use crate::physical_runtime::{
    durability::{
        CommittedRootDelta, CommittedRootInstallation, CommittedRootMembers,
        PhysicalRootPublicationIdentity,
    },
    record_serving::{
        planning::rebased_root::{project_settled_root, RootRebaseContext},
        publication::RootSelectionTail,
    },
    recovery::replay_wal::{RedoMember, RedoPayload},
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
use crate::physical_runtime::record_serving::StagedCandidateFrame;

mod data;
mod group_projection;
mod projection;
mod release;
mod rewrite;
mod selected_release;
mod staging_failure;
use staging_failure::{append, append_denial, settlement, StagingFailure};

pub(in crate::physical_runtime) struct AppliedWal {
    pub(in crate::physical_runtime) frames: u64,
    pub(in crate::physical_runtime) bytes: u64,
    pub(in crate::physical_runtime) blob_drops: usize,
    pub(in crate::physical_runtime) arena_writes: Vec<RecordFrameCoordinate>,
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
        serving: &crate::physical_runtime::ServingPhysicalRuntime,
        placement: AdmittedRecordPlacementPolicy,
        members: Vec<RedoMember>,
        checkpoint_cutoff: Option<u64>,
        observe_arena_writes: bool,
    ) -> Result<AppliedWal, RecoveryFailureKind> {
        let frames = members.len() as u64;
        let mut bytes = 0;
        let mut blob_drops = 0;
        let mut replayed_sources = Vec::new();
        let mut arena_writes = Vec::new();
        for group in members.chunk_by(|left, right| {
            left.binding.group().group_identity() == right.binding.group().group_identity()
        }) {
            let first = &group[0];
            let group_bytes = group.iter().map(|member| member.encoded_bytes).sum();
            let (source, completions) = self
                .stage_recovered_group(
                    serving,
                    placement,
                    group,
                    group_bytes,
                    observe_arena_writes.then_some(&mut arena_writes),
                )
                .map_err(|failure| failure.report(first))?;
            replayed_sources.push(source);
            bytes += group_bytes;
            for (member, completion) in group.iter().zip(completions) {
                blob_drops += completion.blob_drops;
                let fact = CompletedPhysicalMutationFact::from_persisted_terminal(
                    &member.binding,
                    completion.frames,
                    member.payload.source_root_generation() + 1,
                    completion.records,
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
        serving.restore_root_pins_with_replayed_roots(replayed_sources);
        Ok(AppliedWal {
            frames,
            bytes,
            blob_drops,
            arena_writes,
        })
    }

    fn stage_recovered_group(
        &self,
        serving: &crate::physical_runtime::ServingPhysicalRuntime,
        placement: AdmittedRecordPlacementPolicy,
        group: &[RedoMember],
        wal_bytes: u64,
        arena_writes: Option<&mut Vec<RecordFrameCoordinate>>,
    ) -> Result<
        (
            DurablePhysicalRootManifest,
            Vec<group_projection::RecoveredCompletion>,
        ),
        StagingFailure,
    > {
        let (base, current_free_space) = self.root_owner.snapshot();
        let first = &group[0];
        let capacity = match &first.payload {
            RedoPayload::Projection { projection, .. } => {
                projection.root_state().successor_manifest_capacity()
            }
            RedoPayload::Rewrite(_) => base.node_capacity(),
        };
        let placement = placement
            .with_reopened_manifest_capacity(capacity)
            .ok_or(Replay::ManifestCapacity)?;
        let runtime = self
            .runtime
            .upgrade()
            .ok_or(StagingFailure::Media(RecoveryMediaReason::RuntimeReleased))?;
        let group_projection::RecoveredGroupProjection {
            mut prepared,
            allocation_bytes,
            rewrite_data,
            completions,
            growth,
            retain_history_root,
            retain_source_root,
        } = self.project_recovered_group(serving, &base, placement, group)?;
        let allocation = self
            .residency
            .begin_foreground_write_operation(allocation_bytes)
            .map_err(StagingFailure::Residency)?;
        self.restore_recovered_arena_reservations(
            &allocation,
            placement,
            &current_free_space,
            &mut prepared,
        )?;
        let candidate = super::super::append::next_nonzero_random()
            .map_err(|_| StagingFailure::Media(RecoveryMediaReason::IdentityEntropyUnavailable))?;
        self.verify_replay_head_path(&allocation, &prepared)?;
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
        self.root_owner
            .restore_release_step(first, &plan.manifest, self.format.declaration())
            .map_err(staging_failure::release)?;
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
        let mut frames = self.stage_recovery_data(group, rewrite_data.as_ref(), plan.generation)?;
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
        if let Some(arena_writes) = arena_writes {
            // The committed-chain collapse always writes staged arena frames.
            arena_writes.extend(frames.iter().map(StagedCandidateFrame::coordinate).filter(
                |coordinate| {
                    matches!(
                        coordinate.artifact(),
                        RecordArtifactFile::ExtentArena { .. }
                    )
                },
            ));
        }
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
            candidate_mutations: growth,
            retain_history_root,
            retain_source_root,
        };
        self.root_owner
            .install_committed_root(CommittedRootInstallation {
                delta: CommittedRootDelta {
                    identity,
                    group: basis,
                    members,
                    source_root: base.clone(),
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
                discard(
                    installation.delta.frames,
                    StagingFailure::from(Replay::InstallSuccessor),
                )
            })?;
        release::verify_recovered_drop_frames(serving, first)?;
        Ok((base, completions))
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
