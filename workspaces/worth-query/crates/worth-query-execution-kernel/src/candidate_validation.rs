//! The validation step of the candidate publication protocol.

use worth_execution::ExecutionRequest;
use worth_relational::facade::mvcc::{
    BranchBoundRelationalTransaction, TransactionCommitError, ValidatedRelationalProposal,
};
use worth_relational::facade::runtime::{ManagedIndexSourceContextFactory, RelationalRuntime};

/// The staged transaction and its optional borrowed source context for validation.
pub struct StagedCandidate<'a> {
    pub runtime: &'a RelationalRuntime,
    pub transaction: BranchBoundRelationalTransaction,
    pub managed_sources: Option<&'a dyn ManagedIndexSourceContextFactory>,
}

/// Consumes staged transaction custody before the publication phase can open.
pub trait CandidateExecutor: Send + Sync {
    fn evaluate(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: StagedCandidate<'_>,
    ) -> Result<ValidatedRelationalProposal, TransactionCommitError>;
}
