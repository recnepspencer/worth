use super::owner_binding::{RelationalOwnerServiceBinding, RelationalOwnerServiceLifecyclePosture};
use crate::branch::{
    AdmittedRelationalBranchBasis, ArchivedRelationalBranch, RelationalBranchArchiveDenial,
    RelationalBranchDeleteDenial, RelationalBranchDeletionOutcome, RelationalBranchIdentity,
    RelationalBranchNavigationDenial, RelationalBranchTransitionStop,
};

/// Descriptive lifecycle posture of the runtime owner behind a service port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationalOwnerLifecycleObservation {
    Open,
    Closing,
    Closed,
}

/// Cloneable branch-lifecycle service weakly bound to one Relational owner.
#[derive(Debug, Clone)]
pub struct RelationalBranchLifecyclePort {
    owner: RelationalOwnerServiceBinding,
}

impl RelationalBranchLifecyclePort {
    pub(super) fn new(owner: RelationalOwnerServiceBinding) -> Self {
        Self { owner }
    }

    pub fn archive_branch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        identity: &RelationalBranchIdentity,
    ) -> Result<
        ArchivedRelationalBranch,
        RelationalBranchTransitionStop<RelationalBranchArchiveDenial>,
    > {
        let mut owner =
            self.owner
                .admitted_runtime()
                .ok_or(RelationalBranchTransitionStop::Denied(
                    RelationalBranchArchiveDenial::OwnerUnavailable,
                ))?;
        owner.archive_branch(execution, identity)
    }

    pub fn delete_branch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        identity: &RelationalBranchIdentity,
    ) -> Result<
        RelationalBranchDeletionOutcome,
        RelationalBranchTransitionStop<RelationalBranchDeleteDenial>,
    > {
        let mut owner =
            self.owner
                .admitted_runtime()
                .ok_or(RelationalBranchTransitionStop::Denied(
                    RelationalBranchDeleteDenial::OwnerUnavailable,
                ))?;
        owner.delete_branch(execution, identity)
    }

    /// Move `expected`'s live branch head to the commit `target` retains,
    /// authoring no commit. See [`crate::runtime::RelationalRuntime::navigate_branch`].
    pub fn navigate_branch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &AdmittedRelationalBranchBasis,
        target: &AdmittedRelationalBranchBasis,
    ) -> Result<
        AdmittedRelationalBranchBasis,
        RelationalBranchTransitionStop<RelationalBranchNavigationDenial>,
    > {
        let owner = self
            .owner
            .admitted_runtime()
            .ok_or(RelationalBranchTransitionStop::Denied(
                RelationalBranchNavigationDenial::OwnerUnavailable,
            ))?;
        owner.navigate_branch(execution, expected, target)
    }

    /// Prepare the composing owner's successor before the retained head moves.
    pub fn navigate_branch_preparing<T, E>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &AdmittedRelationalBranchBasis,
        target: &AdmittedRelationalBranchBasis,
        prepare: impl FnOnce(&AdmittedRelationalBranchBasis) -> Result<T, E>,
    ) -> Result<Result<T, E>, RelationalBranchTransitionStop<RelationalBranchNavigationDenial>>
    {
        let owner = self
            .owner
            .admitted_runtime()
            .ok_or(RelationalBranchTransitionStop::Denied(
                RelationalBranchNavigationDenial::OwnerUnavailable,
            ))?;
        owner.navigate_branch_preparing(execution, expected, target, prepare)
    }

    pub fn owner_lifecycle_observation(&self) -> RelationalOwnerLifecycleObservation {
        match self.owner.lifecycle_posture() {
            RelationalOwnerServiceLifecyclePosture::Open => {
                RelationalOwnerLifecycleObservation::Open
            }
            RelationalOwnerServiceLifecyclePosture::Closing => {
                RelationalOwnerLifecycleObservation::Closing
            }
            RelationalOwnerServiceLifecyclePosture::Closed => {
                RelationalOwnerLifecycleObservation::Closed
            }
        }
    }
}
