//! Read-only program facts from the same protected owner image and tails.
use super::{WorldCheckpointCoverage, WorldCheckpointImage, WorldCheckpointReadSource};
mod protected_cut;
use crate::durability::{
    WorldDurableHomeBinding, WorldDurableMediumBinding, WorldReadmissionDenial, WorldRecord,
};
use std::sync::Arc;
use worth_foundational::facade::DurableCompositeCommitIdentity;

#[derive(Debug)]
pub struct WorldProgramActivationHistory {
    pub(super) image: WorldCheckpointImage,
    _source: Box<dyn WorldCheckpointReadSource>,
    selected_digest: Option<[u8; 32]>,
    selected_coverage: WorldCheckpointCoverage,
    binding: Arc<WorldDurableMediumBinding>,
}
/// The lifecycle disposition retained by this checkpoint and its admitted tail.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldCheckpointBranchStatus {
    Live,
    Archived,
    Retired,
}

/// Borrows the original admitted record; it grants neither a writer nor a receipt.
pub struct WorldProgramActivationHistoryEntry<'a> {
    head: &'a super::image::WorldImageHead,
    binding: &'a WorldDurableHomeBinding,
}
impl WorldProgramActivationHistory {
    /// Whether durable history retirement removed this commit from live ancestry.
    pub fn is_retired(&self, commit: DurableCompositeCommitIdentity) -> bool {
        commit.owner() == self.binding.binding().owner()
            && self.image.retired_history.contains_key(&commit)
    }
    /// An archive retains the original head, while retirement removes its serving reference.
    pub fn branch_status(
        &self,
        incarnation: worth_foundational::facade::DurableProductBranchIncarnation,
    ) -> Option<WorldCheckpointBranchStatus> {
        if incarnation.owner() != self.binding.binding().owner() {
            return None;
        }
        if let Some(closed) = self.image.retired_branches.get(&incarnation) {
            return Some(if closed.is_archived() {
                WorldCheckpointBranchStatus::Archived
            } else {
                WorldCheckpointBranchStatus::Retired
            });
        }
        self.image
            .branches
            .contains_key(&incarnation)
            .then_some(WorldCheckpointBranchStatus::Live)
    }
    /// Exact discarded branch incarnations preserved by the selected World
    /// image and its admitted tail. Archived branches keep their custody.
    pub fn retired_branch_incarnations(
        &self,
    ) -> impl Iterator<Item = worth_foundational::facade::DurableProductBranchIncarnation> + '_
    {
        self.image
            .retired_branches
            .iter()
            .filter_map(|(branch, retired)| (!retired.is_archived()).then_some(*branch))
    }

    /// Whether durable branch retirement removed this exact branch incarnation.
    pub fn is_branch_retired(
        &self,
        incarnation: worth_foundational::facade::DurableProductBranchIncarnation,
    ) -> bool {
        self.branch_status(incarnation) == Some(WorldCheckpointBranchStatus::Retired)
    }
    /// Resolve the incarnation and lifecycle status for a branch reference at `commit`,
    /// handling both direct commit creators and `reuse_exact` forks sharing `commit`
    /// through the indexed `(commit, incarnation)` map while charging lookup work.
    /// Prefers a live incarnation when the same branch name was later recreated.
    pub fn branch_status_for_commit(
        &self,
        commit: DurableCompositeCommitIdentity,
        branch: &str,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        Option<(
            worth_foundational::facade::DurableProductBranchIncarnation,
            WorldCheckpointBranchStatus,
        )>,
        worth_execution::WorkCeilingDenial,
    > {
        request.consult()?;
        if commit.owner() != self.binding.binding().owner() {
            return Ok(None);
        }
        let mut closed_match = None;
        if let Some(head) = self.image.history.get(&commit) {
            let (head_branch, incarnation, _, _) = head.fields();
            if head_branch.name() == branch
                && let Some(status) = self.branch_status(incarnation)
            {
                if status == WorldCheckpointBranchStatus::Live {
                    return Ok(Some((incarnation, status)));
                }
                closed_match = Some((incarnation, status));
            }
        }
        let mut cursor = (
            commit,
            worth_foundational::facade::DurableProductBranchIncarnation::from_recorded(
                commit.owner(),
                0,
            ),
        );
        while let Some(((found_commit, found_incarnation), head)) =
            self.image.commit_references.first_at_or_after(&cursor)
        {
            request.consult()?;
            if *found_commit != commit {
                break;
            }
            let (head_branch, incarnation, _, _) = head.fields();
            if head_branch.name() == branch
                && let Some(status) = self.branch_status(incarnation)
            {
                if status == WorldCheckpointBranchStatus::Live {
                    return Ok(Some((incarnation, status)));
                }
                closed_match = Some((incarnation, status));
            }
            let Some(next_ordinal) = found_incarnation.ordinal().checked_add(1) else {
                break;
            };
            cursor = (
                commit,
                worth_foundational::facade::DurableProductBranchIncarnation::from_recorded(
                    commit.owner(),
                    next_ordinal,
                ),
            );
        }
        Ok(closed_match)
    }
    /// Resolve the lifecycle status for an exact `(commit, branch, lifecycle_ordinal)` reference
    /// through the indexed `(commit, incarnation)` map while charging lookup work.
    pub fn branch_status_for_commit_incarnation(
        &self,
        commit: DurableCompositeCommitIdentity,
        branch: &str,
        lifecycle_ordinal: u64,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Option<WorldCheckpointBranchStatus>, worth_execution::WorkCeilingDenial> {
        request.consult()?;
        if commit.owner() != self.binding.binding().owner() {
            return Ok(None);
        }
        let incarnation =
            worth_foundational::facade::DurableProductBranchIncarnation::from_recorded(
                commit.owner(),
                lifecycle_ordinal,
            );
        if let Some(head) = self.image.commit_references.get(&(commit, incarnation)) {
            let (head_branch, found_incarnation, _, _) = head.fields();
            if head_branch.name() == branch && found_incarnation == incarnation {
                return Ok(self.branch_status(incarnation));
            }
        }
        Ok(None)
    }
    /// The Native effect published by this exact original World occurrence.
    pub fn recorded_native_commit(
        &self,
        commit: DurableCompositeCommitIdentity,
    ) -> Option<worth_relational::facade::history::CommitId> {
        let entry = self.recorded_entry(commit)?;
        let occurrence = self.image.occurrences.get(&entry.head.event_position())?;
        Some(worth_relational::facade::history::CommitId(
            occurrence.relational()?.commit,
        ))
    }

    /// Descriptive history only: this neither mints a live commit nor admits use.
    pub fn recorded_entry(
        &self,
        commit: DurableCompositeCommitIdentity,
    ) -> Option<WorldProgramActivationHistoryEntry<'_>> {
        if commit.owner() != self.binding.binding().owner() {
            return None;
        }
        self.image
            .history
            .get(&commit)
            .map(|head| WorldProgramActivationHistoryEntry {
                head,
                binding: self.binding.binding(),
            })
    }
    pub fn entry(
        &self,
        commit: &crate::identity::CompositeCommitIdentity,
    ) -> Result<Option<WorldProgramActivationHistoryEntry<'_>>, WorldReadmissionDenial> {
        let owner = commit.owner_identity();
        if owner.durable() != Some(self.binding.binding().owner())
            || owner.home_incarnation_fence().is_none_or(|fence| {
                fence
                    .admit(self.binding.binding().incarnation().fence())
                    .is_err()
            })
        {
            return Err(WorldReadmissionDenial::ForeignOwner);
        }
        let key = DurableCompositeCommitIdentity::from_recorded(
            self.binding.binding().owner(),
            commit.ordinal(),
        );
        Ok(self
            .image
            .history
            .get(&key)
            .map(|head| WorldProgramActivationHistoryEntry {
                head,
                binding: self.binding.binding(),
            }))
    }
}
impl WorldProgramActivationHistoryEntry<'_> {
    pub fn branch(&self) -> &worth_foundational::facade::DurableProductBranchIdentity {
        self.head.fields().0
    }
    pub fn incarnation(&self) -> worth_foundational::facade::DurableProductBranchIncarnation {
        self.head.fields().1
    }
    pub fn generation(&self) -> worth_foundational::facade::DurableProductReferenceGeneration {
        self.head.fields().3
    }

    /// The original's actual execution attribution, unchanged by D16's target.
    pub fn recorded_revision(&self) -> [u8; 32] {
        match &self.head.program_record().record {
            WorldRecord::Branch {
                program_revision, ..
            } => *program_revision,
            WorldRecord::OpenAttempt(open) => open.program_revision,
            WorldRecord::BranchCreated(created) => created.intent.program_revision,
            WorldRecord::Owner { .. }
            | WorldRecord::Occurrence { .. }
            | WorldRecord::Released { .. }
            | WorldRecord::CreationIntent(_)
            | WorldRecord::CreationReleased { .. }
            | WorldRecord::Continued { .. }
            | WorldRecord::PlannedSignalLeg(_)
            | WorldRecord::BranchClosed { .. }
            | WorldRecord::ReferencePolicy(_)
            | WorldRecord::RootAdopted { .. }
            | WorldRecord::Navigated(_)
            | WorldRecord::HistoryRetired { .. } => {
                unreachable!("only admitted origins/opens own history entries")
            }
        }
    }
    /// Branch activation before this effect. Exact acknowledged canonical D16
    /// steps may run under A attribution after installing B; ordinary effects
    /// must match their recorded revision without an exemption.
    pub fn expected_activation(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<[u8; 32], WorldReadmissionDenial> {
        match &self.head.program_record().record {
            WorldRecord::Branch {
                program_revision, ..
            } => Ok(*program_revision),
            WorldRecord::BranchCreated(created) => Ok(created.intent.program_revision),
            WorldRecord::OpenAttempt(open) => match &self.binding.lineage {
                Some(lineage) => lineage.recorded_activation_for_original(
                    &open.association,
                    open.program_revision,
                    request,
                ),
                None => Ok(open.program_revision),
            },
            WorldRecord::Owner { .. }
            | WorldRecord::Occurrence { .. }
            | WorldRecord::Released { .. }
            | WorldRecord::CreationIntent(_)
            | WorldRecord::CreationReleased { .. }
            | WorldRecord::Continued { .. }
            | WorldRecord::PlannedSignalLeg(_)
            | WorldRecord::BranchClosed { .. }
            | WorldRecord::ReferencePolicy(_)
            | WorldRecord::RootAdopted { .. }
            | WorldRecord::Navigated(_)
            | WorldRecord::HistoryRetired { .. } => {
                unreachable!("only admitted origins/opens own history entries")
            }
        }
    }
    pub fn predecessor(&self) -> Option<DurableCompositeCommitIdentity> {
        match &self.head.program_record().record {
            WorldRecord::Branch { .. } => None,
            WorldRecord::OpenAttempt(open) => Some(open.expected.commit),
            WorldRecord::BranchCreated(created) => Some(created.intent.source.commit),
            WorldRecord::Owner { .. }
            | WorldRecord::Occurrence { .. }
            | WorldRecord::Released { .. }
            | WorldRecord::CreationIntent(_)
            | WorldRecord::CreationReleased { .. }
            | WorldRecord::Continued { .. }
            | WorldRecord::PlannedSignalLeg(_)
            | WorldRecord::BranchClosed { .. }
            | WorldRecord::ReferencePolicy(_)
            | WorldRecord::RootAdopted { .. }
            | WorldRecord::Navigated(_)
            | WorldRecord::HistoryRetired { .. } => {
                unreachable!("only admitted origins/opens own history entries")
            }
        }
    }
}
impl WorldProgramActivationHistory {
    /// #388: the live World commit that published exactly this Native effect,
    /// joined by key through the protected image: the subject's association
    /// names an open, that open's commit heads history as that very open, and
    /// the admitted occurrence carries the subject's Relational commit,
    /// position and digest. Anything else is absent, never a guess.
    pub fn resolve_published_native_commit(
        &self,
        owner: crate::identity::RuntimeWorldOwnerIdentity,
        subject: &worth_relational::facade::durability::RelationalAssociatedEffectSubject,
    ) -> Result<Option<crate::identity::CompositeCommitIdentity>, WorldReadmissionDenial> {
        let binding = self.binding.binding();
        if owner.durable() != Some(binding.owner())
            || owner
                .home_incarnation_fence()
                .is_none_or(|fence| fence.admit(binding.incarnation().fence()).is_err())
        {
            return Err(WorldReadmissionDenial::ForeignOwner);
        }
        let Some(association) = subject.association() else {
            return Ok(None);
        };
        let association =
            crate::durability::decode_association(association.as_bytes(), binding.owner().home())
                .map_err(|_| WorldReadmissionDenial::MalformedNativeAssociation)?;
        let Some(open) = self.image.opens.get(&association.attempt()) else {
            return Ok(None);
        };
        if open.association != association {
            return Ok(None);
        }
        let Some(head) = self
            .image
            .history
            .get(&open.commit)
            .filter(|head| head.represents_open(open.open()))
        else {
            return Ok(None);
        };
        let Some(occurrence) = self.image.occurrences.get(&head.event_position()) else {
            return Ok(None);
        };
        let receipt = subject.receipt();
        let bound = occurrence.open() == open.open()
            && occurrence.relational().is_some_and(|relational| {
                relational.commit == receipt.commit_id.0
                    && relational.position == subject.position().0
                    && &relational.digest == subject.artifact_digest()
            });
        Ok(bound
            .then(|| crate::identity::readmission::readmit_commit(owner, open.commit))
            .flatten())
    }
}
