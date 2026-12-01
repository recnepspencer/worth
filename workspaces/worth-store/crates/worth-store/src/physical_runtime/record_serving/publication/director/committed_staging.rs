//! WAL-first foreground staging: a WAL-durable member's data frames and its
//! successor-root frames become committed resident bytes. Nothing is written,
//! synchronized or renamed; checkpoint publishes them later.

use std::num::{NonZeroU64, NonZeroUsize};

use worth_store_buffer_pool::{ForegroundWriteAllocationGrant, PhysicalResidencyPool};
use worth_store_physical_format::RecordArtifactFile;

use super::RecordPublicationDirector;
use crate::physical_runtime::durability::PhysicalDataEffectSettlement;
use crate::physical_runtime::record_serving::publication::StagedRootPublicationCandidate;
use crate::physical_runtime::record_serving::{
    StagedCandidateFrame,
    publication::PublicationPlan,
    residency::frame_ports::{
        CandidateFrame, CandidateFrameCoordinate, CandidateFrameRole,
        StoreCandidateFramePublicationSession,
    },
};
use crate::physical_runtime::{
    DataDispatchedPhysicalMutation, DataSettledPhysicalMutation,
    DataSettledPhysicalMutationMembers, PhysicalDataSettlementOutcome,
    PhysicalDurabilityGroupBasis, RootPublicationCandidatePlan, RootPublicationPlanningMembers,
    WalDurablePhysicalMutation,
};

/// The one stage a WAL-first commit could not finish. Every frame staged
/// before it was discarded, but the WAL frame is durable, so the member stays
/// unresolved for recovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StagingFailure {
    Data,
    RootPreparation,
}

pub(super) struct StagedCommit {
    pub(super) root: StagedRootPublicationCandidate,
    pub(super) frames: Vec<StagedCandidateFrame>,
}

impl RecordPublicationDirector {
    pub(super) fn stage_committed_member(
        &self,
        basis: PhysicalDurabilityGroupBasis,
        durable: WalDurablePhysicalMutation,
    ) -> Result<StagedCommit, StagingFailure> {
        let (settled, mut frames) = self.stage_wal_durable_data(durable)?;
        let settled = match DataSettledPhysicalMutationMembers::admit(
            basis,
            worth_proof::NonEmpty::new(settled, Vec::new()),
        ) {
            Ok(settled) => settled,
            Err(_) => return Err(discard(frames, StagingFailure::Data)),
        };
        match self.stage_settled_root(settled) {
            Ok((root, root_frames)) => {
                frames.extend(root_frames);
                Ok(StagedCommit { root, frames })
            }
            Err(()) => Err(discard(frames, StagingFailure::RootPreparation)),
        }
    }

    fn stage_wal_durable_data(
        &self,
        durable: WalDurablePhysicalMutation,
    ) -> Result<(DataSettledPhysicalMutation, Vec<StagedCandidateFrame>), StagingFailure> {
        let declaration =
            super::durable_data::candidate_declaration(&durable, self.current_root().generation())
                .ok_or(StagingFailure::Data)?;
        let count =
            NonZeroUsize::new(declaration.declarations().len()).ok_or(StagingFailure::Data)?;
        let metadata = PhysicalResidencyPool::candidate_batch_operation_bytes(count)
            .ok_or(StagingFailure::Data)?;
        let bytes = declaration
            .total_frame_bytes()
            .checked_add(metadata.get())
            .and_then(NonZeroU64::new)
            .ok_or(StagingFailure::Data)?;
        let allocation = self
            .residency
            .begin_foreground_write_operation(bytes)
            .map_err(|_| StagingFailure::Data)?;
        let mut residency = self
            .residency
            .begin_candidate_publication(&allocation, declaration)
            .map_err(|_| StagingFailure::Data)?;
        let mut frames = Vec::new();
        let mut effects = Vec::new();
        for frame in durable.data_frames().ok_or(StagingFailure::Data)? {
            let basis = frame.basis().clone();
            let target = basis.target();
            let coordinate = target.coordinate();
            let candidate = CandidateFrame::new(
                super::durable_data::candidate_role(target.kind()),
                CandidateFrameCoordinate::new(coordinate.artifact(), coordinate.offset()),
                frame.bytes().to_vec(),
            );
            match residency.stage_frame(candidate) {
                Ok(staged) => {
                    effects.push(PhysicalDataEffectSettlement::staged(
                        basis,
                        staged.coordinate(),
                        staged.payload_digest(),
                    ));
                    frames.push(staged);
                }
                Err(_) => return Err(discard(frames, StagingFailure::Data)),
            }
        }
        if residency.require_complete().is_err() {
            return Err(discard(frames, StagingFailure::Data));
        }
        drop(residency);
        match DataDispatchedPhysicalMutation::new(durable, effects).settle_exact_effects() {
            PhysicalDataSettlementOutcome::Settled(settled) => Ok((settled, frames)),
            PhysicalDataSettlementOutcome::InspectionRequired { .. } => {
                Err(discard(frames, StagingFailure::Data))
            }
        }
    }

    /// Plans the successor of the committed root and stages its frames.
    fn stage_settled_root(
        &self,
        settled: DataSettledPhysicalMutationMembers,
    ) -> Result<(StagedRootPublicationCandidate, Vec<StagedCandidateFrame>), ()> {
        let (current_root, current_free_space) = self.root_owner.snapshot();
        if settled
            .members()
            .iter()
            .any(|member| member.prepared_root_source_generation() != current_root.generation())
        {
            return Err(());
        }
        let planning = RootPublicationPlanningMembers::from_settled(settled);
        let (candidate, allocation) = self
            .plan_root_publication_candidate(
                current_root,
                current_free_space,
                planning,
                |_, identity, source| self.root_owner.begin_committed_group(identity, source),
            )
            .map_err(|_| ())?;
        self.stage_root_candidate(candidate, &allocation)
    }

    fn stage_root_candidate(
        &self,
        candidate: RootPublicationCandidatePlan,
        allocation: &ForegroundWriteAllocationGrant,
    ) -> Result<(StagedRootPublicationCandidate, Vec<StagedCandidateFrame>), ()> {
        let declaration = candidate.frame_set().map_err(|_| ())?;
        let mut residency = self
            .residency
            .begin_candidate_publication(allocation, declaration)
            .map_err(|_| ())?;
        let (basis, mut plan) = candidate.into_write_parts();
        let frames = stage_root_frames(&mut plan, &mut residency)?;
        if residency.require_complete().is_err() {
            return Err(discard(frames, ()));
        }
        let mut artifacts = frames
            .iter()
            .map(StagedCandidateFrame::artifact)
            .collect::<Vec<_>>();
        artifacts.sort_unstable();
        artifacts.dedup();
        Ok((
            basis.complete_stage(plan, artifacts.into_boxed_slice()),
            frames,
        ))
    }
}

/// Stages manifests, the root manifest, both selector candidates and the
/// catalog candidate in the order a root publication writes them.
fn stage_root_frames(
    plan: &mut PublicationPlan,
    residency: &mut StoreCandidateFramePublicationSession<'_>,
) -> Result<Vec<StagedCandidateFrame>, ()> {
    let mut targets = Vec::with_capacity(plan.manifests.len() + 4);
    for (target, bytes) in &mut plan.manifests {
        let role = if matches!(target.artifact(), RecordArtifactFile::ExtentArena { .. }) {
            CandidateFrameRole::ExtentManifest
        } else {
            CandidateFrameRole::ManifestBlock
        };
        targets.push((
            role,
            CandidateFrameCoordinate::new(target.artifact(), target.offset()),
            std::mem::take(bytes),
        ));
    }
    targets.push((
        CandidateFrameRole::RootManifest,
        CandidateFrameCoordinate::new(plan.root, 0),
        std::mem::take(&mut plan.root_bytes),
    ));
    targets.push((
        CandidateFrameRole::RootSelectorCandidate,
        CandidateFrameCoordinate::new(plan.previous_selector_candidate, 0),
        std::mem::take(&mut plan.previous_selector_bytes),
    ));
    targets.push((
        CandidateFrameRole::RootSelectorCandidate,
        CandidateFrameCoordinate::new(plan.current_selector_candidate, 0),
        std::mem::take(&mut plan.current_selector_bytes),
    ));
    targets.push((
        CandidateFrameRole::CatalogCandidate,
        CandidateFrameCoordinate::new(plan.candidate, 0),
        std::mem::take(&mut plan.catalog_bytes),
    ));
    let mut frames = Vec::with_capacity(targets.len());
    for (role, coordinate, bytes) in targets {
        match residency.stage_frame(CandidateFrame::new(role, coordinate, bytes)) {
            Ok(staged) => frames.push(staged),
            Err(_) => return Err(discard(frames, ())),
        }
    }
    Ok(frames)
}

/// Discards frames staged by a commit that did not install; they were never
/// readable through any root.
pub(super) fn discard<Failure>(frames: Vec<StagedCandidateFrame>, failure: Failure) -> Failure {
    for frame in frames {
        let _ = frame.into_resident().discard_candidate();
    }
    failure
}
