//! The branch state a recovered retained-commit navigation installed.
//!
//! A navigation moves a live branch head to a retained commit and advances
//! the branch's generation and truth version by exactly one, authoring no
//! commit. Replay registers the moved state against the selected commit's
//! root, so the state right after a step is found from the state it left and
//! the commit it selected.
use super::RecoveredRootInventory;
use worth_relational_branch::internal_port::branch::basis_descriptor_owner::RelationalBranchBasisDescriptorOwnerPort as _;
use worth_relational_branch::internal_port::branch::recorded_basis::copying::CanonicalDescription;
use worth_relational_branch::internal_port::branch::recorded_basis::{
    RecordedRelationalComponentReference as Recorded,
    RecordedRelationalComponentReferenceOwnerPort as _,
    RecordedRelationalComponentTarget as Target,
};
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
        let Some(observations) = self.publication_observations(target.receipt().commit_id) else {
            return Ok(None);
        };
        let prior = before.descriptor();
        let generation = prior.reference().generation().get().checked_add(1);
        let truth = prior.truth_version().as_u64().checked_add(1);
        let found = observations
            .iter()
            .filter_map(|observed| observed.in_canonical_frame().ok())
            .find(|observed| {
                observed.branch_id() == prior.branch_id()
                    && Some(observed.reference().generation().get()) == generation
                    && Some(observed.truth_version().as_u64()) == truth
            });
        let Some(descriptor) = found else {
            return Ok(None);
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
}
