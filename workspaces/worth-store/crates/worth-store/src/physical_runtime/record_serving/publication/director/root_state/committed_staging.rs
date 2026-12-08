//! WAL-first foreground staging: a WAL-durable member's data frames and the
//! frames readers of its successor root reach become committed resident
//! bytes. Nothing is written, synchronized or renamed; checkpoint publishes
//! them later. The successor's root-selection tail is not staged: only the
//! root a checkpoint publishes writes one, so the commit keeps its
//! descriptor.

use std::num::{NonZeroU64, NonZeroUsize};

use worth_store_buffer_pool::{ForegroundWriteAllocationGrant, PhysicalResidencyPool};
use worth_store_physical_format::RecordArtifactFile;

use super::RootStateOwner;
use crate::physical_runtime::durability::PhysicalDataEffectSettlement;
use crate::physical_runtime::integrity::{CarriedInlinePageAdmission, CarriedManifestFrames};
use crate::physical_runtime::record_serving::publication::{
    RootSelectionTail, StagedRootPublicationCandidate,
};
use crate::physical_runtime::record_serving::{
    publication::PublicationPlan,
    residency::frame_ports::{
        CandidateFrame, CandidateFrameCoordinate, CandidateFrameRole,
        StoreCandidateFramePublicationSession,
    },
    StagedCandidateFrame,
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
pub(in super::super) enum StagingFailure {
    Data,
    RootPreparation,
}

pub(in super::super) struct StagedCommit {
    pub(in super::super) root: StagedRootPublicationCandidate,
    pub(in super::super) frames: Vec<StagedCandidateFrame>,
    pub(in super::super) tail: RootSelectionTail,
}

impl RootStateOwner {
    pub(in super::super) fn stage_committed_member(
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
            Ok(StagedRoot {
                root,
                frames: root_frames,
                tail,
                carried,
            }) => {
                frames.extend(root_frames);
                self.residency.carry_manifest_frames(carried);
                Ok(StagedCommit { root, frames, tail })
            }
            Err(()) => Err(discard(frames, StagingFailure::RootPreparation)),
        }
    }

    fn stage_wal_durable_data(
        &self,
        durable: WalDurablePhysicalMutation,
    ) -> Result<(DataSettledPhysicalMutation, Vec<StagedCandidateFrame>), StagingFailure> {
        // A membership-only repack stages no data frame.
        if durable.root_only().is_some() {
            return match DataDispatchedPhysicalMutation::from_root_only(durable)
                .settle_exact_effects()
            {
                PhysicalDataSettlementOutcome::Settled(settled) => Ok((settled, Vec::new())),
                PhysicalDataSettlementOutcome::InspectionRequired { .. } => {
                    Err(StagingFailure::Data)
                }
            };
        }
        let declaration = super::super::durable_data::candidate_declaration(
            &durable,
            self.root_owner.snapshot().0.generation(),
        )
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
            let role = super::super::durable_data::candidate_role(frame.basis().target().kind());
            match residency.stage_wal_bound_frame(role, frame) {
                Ok(staged) => {
                    effects.push(PhysicalDataEffectSettlement::staged(
                        frame.basis().clone(),
                        staged.frame.coordinate(),
                        staged.payload_digest,
                    ));
                    frames.push(staged.frame);
                }
                Err(_) => return Err(discard(frames, StagingFailure::Data)),
            }
        }
        if residency.require_complete().is_err() {
            return Err(discard(frames, StagingFailure::Data));
        }
        drop(residency);
        let carried = durable
            .data_frames()
            .and_then(CarriedInlinePageAdmission::from_last_inline_page);
        match DataDispatchedPhysicalMutation::new(durable, effects).settle_exact_effects() {
            PhysicalDataSettlementOutcome::Settled(settled) => {
                if let Some(carried) = carried {
                    self.residency.carry_inline_page(carried);
                }
                Ok((settled, frames))
            }
            PhysicalDataSettlementOutcome::InspectionRequired { .. } => {
                Err(discard(frames, StagingFailure::Data))
            }
        }
    }

    /// Plans the successor of the committed root and stages its frames.
    fn stage_settled_root(
        &self,
        settled: DataSettledPhysicalMutationMembers,
    ) -> Result<StagedRoot, ()> {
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
    ) -> Result<StagedRoot, ()> {
        let declaration = candidate.committed_frame_set().map_err(|_| ())?;
        let (basis, mut plan) = candidate.into_write_parts();
        let tail = RootSelectionTail::new(
            self.durability.store_identity(),
            self.format.declaration(),
            plan.candidate,
            plan.generation,
        )
        .ok_or(())?;
        let mut residency = self
            .residency
            .begin_candidate_publication(allocation, declaration)
            .map_err(|_| ())?;
        let (frames, carried) = stage_root_frames(&mut plan, &mut residency)?;
        if residency.require_complete().is_err() {
            discard_frames(frames);
            return Err(());
        }
        let mut artifacts = frames
            .iter()
            .map(StagedCandidateFrame::artifact)
            .collect::<Vec<_>>();
        artifacts.sort_unstable();
        artifacts.dedup();
        Ok(StagedRoot {
            root: basis.complete_stage(plan, artifacts.into_boxed_slice()),
            frames,
            tail,
            carried: CarriedManifestFrames::from_staged(carried),
        })
    }
}

struct StagedRoot {
    root: StagedRootPublicationCandidate,
    frames: Vec<StagedCandidateFrame>,
    tail: RootSelectionTail,
    /// The staged routing and membership blocks the next commit reads.
    carried: Option<CarriedManifestFrames>,
}

/// Stages manifests and the root manifest in the order a root publication
/// writes them, and returns the submitted bytes of each manifest block.
pub(in super::super) fn stage_root_frames(
    plan: &mut PublicationPlan,
    residency: &mut StoreCandidateFramePublicationSession<'_>,
) -> Result<StagedRootFrames, ()> {
    let count = plan.manifests.len() + 1;
    let manifests = plan.manifests.iter_mut().map(|(target, bytes)| {
        let role = if matches!(target.artifact(), RecordArtifactFile::ExtentArena { .. }) {
            CandidateFrameRole::ExtentManifest
        } else {
            CandidateFrameRole::ManifestBlock
        };
        (
            role,
            CandidateFrameCoordinate::new(target.artifact(), target.offset()),
            std::mem::take(bytes),
        )
    });
    let root = std::iter::once_with(|| {
        (
            CandidateFrameRole::RootManifest,
            CandidateFrameCoordinate::new(plan.root, 0),
            std::mem::take(&mut plan.root_bytes),
        )
    });
    let mut frames = Vec::with_capacity(count);
    let mut blocks = Vec::new();
    for (role, coordinate, bytes) in manifests.chain(root) {
        match residency.stage_frame_returning_bytes(CandidateFrame::new(role, coordinate, bytes)) {
            Ok((staged, bytes)) => {
                if role == CandidateFrameRole::ManifestBlock {
                    blocks.push((staged.artifact(), bytes));
                }
                frames.push(staged);
            }
            Err(_) => {
                discard_frames(frames);
                return Err(());
            }
        }
    }
    Ok((frames, blocks))
}

pub(in super::super) type StagedRootFrames = (
    Vec<StagedCandidateFrame>,
    Vec<(RecordArtifactFile, Vec<u8>)>,
);

/// Discards frames staged by a commit that did not install; they were never
/// readable through any root.
pub(in super::super) fn discard<Failure>(
    frames: Vec<StagedCandidateFrame>,
    failure: Failure,
) -> Failure {
    discard_frames(frames);
    failure
}

fn discard_frames(frames: Vec<StagedCandidateFrame>) {
    for frame in frames {
        let _ = frame.into_resident().discard_candidate();
    }
}
