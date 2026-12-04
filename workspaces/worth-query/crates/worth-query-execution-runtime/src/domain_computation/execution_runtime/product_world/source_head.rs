use worth_relational::facade::branch::{
    AdmittedRelationalBranchBasis, RelationalBranchBasisDenial, RelationalBranchBasisMismatchAxis,
    RelationalBranchIdentityDenial,
};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_bridge::facade::{TruthBranchIdentity, TruthSnapshotIdentity};

use super::WorthQueryRelationalSourceOwner;

impl WorthQueryRelationalSourceOwner {
    pub fn current_truth_snapshot(
        &self,
        branch: &TruthBranchIdentity,
    ) -> Result<Option<TruthSnapshotIdentity>, RelationalBranchBasisDenial> {
        Ok(self
            .bridge_head
            .lock()
            .map_err(|_| RelationalBranchBasisDenial::OwnerUnavailable)?
            .as_ref()
            .filter(|head| head.branch_identity() == branch)
            .map(|head| head.snapshot_identity().clone()))
    }

    pub fn bind_current_truth_head(
        &self,
        phase: &crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'_>,
        branch: &BranchId,
    ) -> Result<TruthSnapshotIdentity, WorthQuerySourceHeadDenial> {
        let execution = phase.request_for_source(self.runtime_instance_id)?;
        self.bind_current_truth_head_with_request(&execution, branch)
            .map_err(Into::into)
    }

    pub fn bind_current_truth_head_with_request(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        branch: &BranchId,
    ) -> Result<TruthSnapshotIdentity, RelationalBranchBasisDenial> {
        let basis = self.with_runtime_request(execution, |execution, runtime| {
            execution
                .check_live()
                .map_err(super::source_owner::branch_read_stop)?;
            let identity = runtime.branch_identity(branch).map_err(identity_denial)?;
            runtime.observe_branch(&identity).map(|(_, basis)| basis)
        })?;
        let head = self.source.bind_branch_head_basis_for_bridge(&basis)?;
        let snapshot = head.snapshot_identity().clone();
        *self
            .bridge_head
            .lock()
            .map_err(|_| RelationalBranchBasisDenial::OwnerUnavailable)? = Some(head);
        Ok(snapshot)
    }

    pub fn bind_truth_head_basis_in_runtime(
        &self,
        runtime: &RelationalRuntime,
        basis: &AdmittedRelationalBranchBasis,
    ) -> Result<TruthSnapshotIdentity, RelationalBranchBasisDenial> {
        let head = self
            .source
            .bind_branch_head_basis_for_bridge_in_runtime(runtime, basis)?;
        let snapshot = head.snapshot_identity().clone();
        *self
            .bridge_head
            .lock()
            .map_err(|_| RelationalBranchBasisDenial::OwnerUnavailable)? = Some(head);
        Ok(snapshot)
    }
}

/// An installed head read retains its native or phase custody refusal.
#[derive(Debug)]
pub enum WorthQuerySourceHeadDenial {
    Native(RelationalBranchBasisDenial),
    ForeignPhase(crate::domain_computation::primary_graph::WorthQueryForeignAdvancementPhase),
}
impl From<RelationalBranchBasisDenial> for WorthQuerySourceHeadDenial {
    fn from(denial: RelationalBranchBasisDenial) -> Self {
        Self::Native(denial)
    }
}
impl From<crate::domain_computation::primary_graph::WorthQueryForeignAdvancementPhase>
    for WorthQuerySourceHeadDenial
{
    fn from(
        denial: crate::domain_computation::primary_graph::WorthQueryForeignAdvancementPhase,
    ) -> Self {
        Self::ForeignPhase(denial)
    }
}

fn identity_denial(denial: RelationalBranchIdentityDenial) -> RelationalBranchBasisDenial {
    match denial {
        RelationalBranchIdentityDenial::UnknownBranch(branch) => {
            RelationalBranchBasisDenial::UnknownBranch(branch)
        }
        RelationalBranchIdentityDenial::ForeignRuntime {
            expected_runtime_instance_id,
            actual_runtime_instance_id,
        } => RelationalBranchBasisDenial::ForeignRuntime {
            expected_runtime_instance_id,
            actual_runtime_instance_id,
        },
        RelationalBranchIdentityDenial::IdentityMismatch => {
            RelationalBranchBasisDenial::MixedAxis(RelationalBranchBasisMismatchAxis::Branch)
        }
    }
}

worth_query_admission::query_denial_report!(WorthQuerySourceHeadDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Native(..) => description!("query.runtime.source_head.native", InvalidInput, "Source head: native."),
        Self::ForeignPhase(cause) => description!(
            "query.runtime.source_head.foreign_phase",
            from cause,
            "Source head: foreign phase.",
        ),
    }
});

impl std::error::Error for WorthQuerySourceHeadDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ForeignPhase(cause) => Some(cause),
            Self::Native(cause) => Some(cause),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn native_source_head_retains_the_branch_basis_cause() {
        let cause = RelationalBranchBasisDenial::TimedOut;
        let denial = WorthQuerySourceHeadDenial::Native(cause.clone());
        assert_eq!(
            denial.source().and_then(|source| source.downcast_ref()),
            Some(&cause)
        );
    }
}
