//! Validation and inspection of an ordinary staged image with no publication handoff.
use super::proposal_source::RelationalProposalSource;
use crate::mvcc::BranchBoundRelationalTransaction;
use crate::runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead, RelationalRuntime};
use crate::transactions::data::TransactionCommitError;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisFieldsPort as _;
use worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::origin_denial;
use worth_relational_publication::internal_port::visibility::materialization::read_records::reader::pinned_read::candidate::RelationalPinnedReadOwnerPort as _;

impl RelationalRuntime {
    /// Run the ordinary proposal validator and lend its unpublished image to
    /// the inspector. The transaction stays with the caller on every outcome.
    /// Committing still requires the consuming validation and publication path.
    ///
    /// Home transitions and coupled producers have their own preparation
    /// protocols and cannot be inspected with this entry point.
    pub fn with_validated_staged_read(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        transaction: &mut BranchBoundRelationalTransaction,
        inspect: &mut dyn FnMut(&RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>),
    ) -> Result<(), TransactionCommitError> {
        worth_execution::run_with_execution_stack(move || {
            if transaction.intent != crate::mvcc::RelationalTransactionIntent::ordinary()
                || transaction.home_step.is_some()
                || transaction.authored_coupling.is_some()
                || transaction.recorded_result_schema().is_some()
            {
                return Err(origin_denial(
                    "scoped validation requires an ordinary transaction",
                ));
            }
            crate::authority::commit::pipeline::consult_stage(
                execution,
                crate::authority::commit::pipeline::CommitStage::Validation,
            )?;
            let runtime = self.preparation_runtime_snapshot();
            let runtime = runtime.select_home_contracts(&transaction.basis, None, None)?;
            let runtime = if execution.is_leased() {
                runtime.with_commit_work_budget(None)
            } else {
                runtime
            };
            let round = runtime
                .prepare_validated_round(
                    execution,
                    transaction,
                    &RelationalProposalSource::Transaction,
                    None,
                )
                .map_err(crate::execution::allocation_commit_error)?;
            let validated = round.value();
            let draft = &validated.mutation;
            let pin = RelationalPinnedRead::capture_applied(
                execution,
                &runtime,
                transaction.basis(),
                &validated.identity,
                0,
                draft.state(),
                draft.candidate_content(),
                draft.candidate_symbols(),
                &draft.outcome.effect.publication.changed_records,
                None,
                None,
            )?;
            super::require_not_interrupted(
                &transaction.control,
                &transaction.basis.owner_inner().retention_binding,
                crate::mvcc::RelationalInterruptionBoundary::ProposalValidation,
            )?;
            inspect(&pin);
            Ok(())
        })
    }
}
