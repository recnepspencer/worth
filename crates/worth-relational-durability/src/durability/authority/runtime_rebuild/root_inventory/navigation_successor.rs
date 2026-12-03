//! The branch state a recovered retained-commit navigation installed.
//!
//! A navigation moves a live branch head to a retained commit and advances
//! the branch's generation and truth version by exactly one, authoring no
//! commit. Replay registers the moved state against the selected commit's
//! root, so the state right after a step is found from the state it left and
//! the commit it selected.
//!
//! A checkpoint taken after a later step holds only the latest state: an
//! earlier step's state was released when the next step moved the head. Every
//! other axis of a branch state is its root's, so recovery derives that state
//! from the one the step left and the commit it selected, once the recovered
//! branch has advanced at least that far.
use super::RecoveredRootInventory;
use contracts::branch::reference::observation::RelationalBranchReferenceObservation;
use contracts::branch::version::RelationalBranchVersion;
use contracts::history::data::coordinates::CommitId;
use worth_foundational::facade::{FoundationalBranchReferenceGeneration, FoundationalBranchTarget};
use worth_relational_branch::internal_port::branch::basis_descriptor::{
    RelationalBranchBasisDescriptor, RelationalBranchBasisPosture,
    RelationalLiveBranchBasisDescriptorAxes,
};
use worth_relational_branch::internal_port::branch::basis_descriptor_owner::RelationalBranchBasisDescriptorOwnerPort as _;
use worth_relational_branch::internal_port::branch::recorded_basis::copying::CanonicalDescription;
use worth_relational_branch::internal_port::branch::recorded_basis::{
    RecordedRelationalComponentReference as Recorded,
    RecordedRelationalComponentReferenceOwnerPort as _,
    RecordedRelationalComponentTarget as Target,
};
use worth_relational_contracts::internal_port as contracts;
use worth_relational_contracts::internal_port::branch::recorded_basis::refusal::RelationalRecordedComponentRefusal as Refusal;

impl RecoveredRootInventory {
    /// The recorded state of `before`'s branch right after the recovered
    /// navigation from `before` to `selected`'s commit, or `None` when
    /// recovery holds no such step.
    ///
    /// Cost: one scan of the selected commit's recorded observations.
    pub fn navigation_successor(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        before: &Recorded,
        selected: &Recorded,
    ) -> Result<Option<Recorded>, Refusal> {
        // A step always selects a committed root.
        let Target::Canonical(target) = selected.target() else {
            return Ok(None);
        };
        let commit = target.receipt().commit_id;
        let Some(observations) = self.publication_observations(commit) else {
            return Ok(None);
        };
        let prior = before.descriptor();
        let (Some(generation), Some(truth)) = (
            prior.reference().generation().get().checked_add(1),
            prior.truth_version().as_u64().checked_add(1),
        ) else {
            return Ok(None);
        };
        let found = observations
            .iter()
            .filter_map(|observed| observed.in_canonical_frame().ok())
            .find(|observed| {
                observed.branch_id() == prior.branch_id()
                    && observed.reference().generation().get() == generation
                    && observed.truth_version().as_u64() == truth
            });
        let descriptor = match found {
            Some(descriptor) => descriptor,
            None => match self.derived_successor(prior, selected.descriptor(), generation, truth) {
                Some(descriptor) => {
                    self.navigated
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .push((commit, descriptor.clone()));
                    descriptor
                }
                None => return Ok(None),
            },
        };
        Recorded::copy_original(
            execution,
            &descriptor,
            Some(CanonicalDescription {
                receipt: target.receipt(),
                position: target.position(),
                artifact_digest: *target.artifact_digest(),
                roots: target.roots(),
            }),
        )
        .map(Some)
    }

    /// A state `navigation_successor` derived for `commit`, if `recorded`
    /// names one.
    pub(super) fn navigated_state(
        &self,
        commit: CommitId,
        recorded: &Recorded,
    ) -> Option<RelationalBranchBasisDescriptor> {
        self.navigated
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .find(|(selected, descriptor)| {
                *selected == commit && descriptor == recorded.descriptor()
            })
            .map(|(_, descriptor)| descriptor.clone())
    }

    /// The state a step from `prior` to `selected`'s root left, when the
    /// recovered branch already stands at or past it. A branch still short
    /// of it never took the step.
    fn derived_successor(
        &self,
        prior: &RelationalBranchBasisDescriptor,
        selected: &RelationalBranchBasisDescriptor,
        generation: u64,
        truth: u64,
    ) -> Option<RelationalBranchBasisDescriptor> {
        let &(reached, reached_truth) = self.heads.get(prior.branch_id())?;
        let FoundationalBranchTarget::Basis(_) = selected.reference().target() else {
            return None;
        };
        if reached < generation
            || reached_truth < truth
            || prior.posture() != RelationalBranchBasisPosture::Live
            || prior.runtime_instance_id() != selected.runtime_instance_id()
        {
            return None;
        }
        let reference = RelationalBranchReferenceObservation::new(
            prior.reference().branch_id().clone(),
            selected.reference().target().clone(),
            FoundationalBranchReferenceGeneration::new(generation),
        );
        Some(RelationalBranchBasisDescriptor::with_recorded_posture(
            RelationalLiveBranchBasisDescriptorAxes {
                runtime_instance_id: prior.runtime_instance_id(),
                branch_id: std::sync::Arc::clone(prior.shared_branch_id()),
                reference,
                truth_version: RelationalBranchVersion::new(truth),
                root_identity: selected.root_identity(),
                schema_commitment: selected.schema_commitment(),
                visibility_commitment: selected.visibility_commitment(),
            },
            RelationalBranchBasisPosture::Live,
        ))
    }
}
