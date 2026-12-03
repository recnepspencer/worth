//! Join a retained scoped cache to already readmitted native history authority.
use worth_execution::ExecutionRequest;
use worth_foundational::FoundationalBranchTarget;
use worth_relational_contracts::internal_port::branch::target::RelationalBranchTargetOwnerPort as _;

use crate::branch::target::RelationalBranchTarget;
use crate::durability::data::recovery_errors::{DurabilityError, DurabilityErrorOwnerPort as _};
use crate::durability::data::recovery_stop::RelationalRecoveryStop;
use crate::history::data::{BranchId, CommitId};
use crate::identity::data::VersionId;
use crate::schema::data::SchemaVersionId;

use super::{history_recovery_lineage::validate_branch_target_lineage, HistorySubsystem};

impl HistorySubsystem {
    /// A cache may lag its observing branch. Its immutable basis must still
    /// belong to that branch's own stream or the first-parent history inherited at its fork.
    /// The caller has already validated the recovered branch cells and roots.
    pub fn validate_recovered_scoped_index_basis(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: &BranchId,
        commit: CommitId,
        version: VersionId,
        schema: SchemaVersionId,
    ) -> Result<BranchId, RelationalRecoveryStop> {
        let cell = self.branch_cell(branch).ok_or_else(|| {
            DurabilityError::corrupt_checkpoint(format!(
                "checkpoint scoped index names unissued branch `{}`",
                branch.0
            ))
        })?;
        let artifact = self.commit_artifact(commit).ok_or_else(|| {
            DurabilityError::corrupt_checkpoint(format!(
                "checkpoint scoped index names missing commit `{}`",
                commit.0
            ))
        })?;
        if artifact.version_id() != version || artifact.schema_version() != schema {
            return Err(DurabilityError::corrupt_checkpoint(
                "checkpoint scoped index basis mismatches admitted commit",
            )
            .into());
        }
        let target = FoundationalBranchTarget::basis(RelationalBranchTarget::from_commit_receipt(
            self.runtime_instance_id,
            &artifact.receipt(),
            artifact.roots().clone(),
        ));
        validate_branch_target_lineage(
            execution,
            self,
            branch,
            &target,
            cell.fork_source_branch_id().as_ref(),
            cell.fork_provenance().as_ref(),
        )?;
        Ok(artifact.identity().authoring_branch().clone())
    }
}
