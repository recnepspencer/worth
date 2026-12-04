//! Evaluate the Native rule plan with the candidate's declared source context.

use worth_execution::ExecutionRequest;
use worth_query_execution_kernel::facade::{CandidateExecutor, StagedCandidate};
use worth_relational::facade::mvcc::{TransactionCommitError, ValidatedRelationalProposal};

pub struct InstalledCandidateEvaluator;

impl CandidateExecutor for InstalledCandidateEvaluator {
    fn evaluate(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: StagedCandidate<'_>,
    ) -> Result<ValidatedRelationalProposal, TransactionCommitError> {
        let StagedCandidate {
            runtime,
            transaction,
            managed_sources,
        } = candidate;
        match managed_sources {
            Some(context) => runtime.validate_branch_transaction_with_source_context(
                execution,
                transaction,
                context,
            ),
            None => runtime.validate_branch_transaction(execution, transaction),
        }
    }
}
