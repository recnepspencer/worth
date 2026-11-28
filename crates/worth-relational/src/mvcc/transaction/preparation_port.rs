use worth_relational_publication::internal_port::mvcc::publication::candidate::{DiscardedRelationalCommitCandidateOwnerPort as _, PreparedRelationalCommitCandidateOwnerPort as _};
use worth_relational_contracts::internal_port::transactions::data::outcomes::commit_conflict::CommitConflictOwnerPort as _;
use worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::TransactionCommitErrorOwnerPort as _;
use crate::runtime::{RelationalPreparationOwnerBinding, RelationalPreparationRuntime};
use crate::transactions::data::TransactionCommitError;
#[path = "preparation_port/selection_admission.rs"]
mod selection_admission;
#[path = "preparation_port/selection_preparation.rs"]
mod selection_preparation;

/// Cloneable transaction-preparation service bound to one live relational
/// runtime owner.
///
/// Clones share the runtime's narrow preparation authorities. Candidate
/// settlement remains exclusively owned by [`crate::mvcc::RelationalPublicationPort`].
#[derive(Debug, Clone)]
pub struct RelationalPreparationPort {
    pub(in crate::mvcc) binding: RelationalPreparationOwnerBinding,
}

impl RelationalPreparationPort {
    pub(crate) fn new(binding: RelationalPreparationOwnerBinding) -> Self {
        Self { binding }
    }

    /// Read the sealed candidate's exact, value-free canonical change scope
    /// before publication. This does not consume or mutate the candidate.
    pub fn summarize_prepared_candidate(
        &self,
        candidate: &crate::mvcc::PreparedRelationalCommitCandidate,
        budget: super::PreparedRelationalChangeSummaryBudget,
    ) -> Result<super::PreparedRelationalChangeSummary, super::PreparedRelationalChangeSummaryDenial>
    {
        use super::PreparedRelationalChangeSummaryDenial as Denial;

        let runtime = self.binding.runtime_snapshot();
        let _operation = runtime.admit_operation().ok_or(Denial::OwnerUnavailable)?;
        if candidate.runtime_instance_id() != runtime.runtime_instance_id()
            || !candidate.belongs_to_publication_owner(&runtime.publication_binding())
        {
            return Err(Denial::ForeignCandidate);
        }
        super::prepared_change_summary::summarize(candidate, budget)
    }

    /// Validate a branch-bound transaction and register its immutable
    /// publication candidate without requiring exclusive runtime access.
    pub fn prepare_branch_transaction(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        transaction: crate::mvcc::BranchBoundRelationalTransaction,
    ) -> Result<crate::mvcc::PreparedRelationalCommitCandidate, TransactionCommitError> {
        worth_execution::run_with_execution_stack(move || {
            self.prepare_branch_transaction_on_execution_stack(execution, transaction)
        })
    }

    #[inline(never)]
    fn prepare_branch_transaction_on_execution_stack(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        transaction: crate::mvcc::BranchBoundRelationalTransaction,
    ) -> Result<crate::mvcc::PreparedRelationalCommitCandidate, TransactionCommitError> {
        crate::authority::commit::pipeline::consult_stage(
            execution,
            crate::authority::commit::pipeline::CommitStage::Validation,
        )?;
        self.prepare_consulted_branch_transaction(execution, transaction)
    }

    pub(crate) fn prepare_consulted_branch_transaction(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        transaction: crate::mvcc::BranchBoundRelationalTransaction,
    ) -> Result<crate::mvcc::PreparedRelationalCommitCandidate, TransactionCommitError> {
        let _operation = self.admit_operation()?;
        let configuration = self.binding.configuration_binding();
        let epoch = configuration.operation();
        let runtime = self.binding.runtime_snapshot_from(&epoch);
        let runtime = if execution.is_leased() {
            runtime.with_commit_work_budget(None)
        } else {
            runtime
        };
        let proposal = runtime
            .validate_consulted_branch_transaction(execution, transaction)
            .map_err(attach_validation_rejection)?;
        #[cfg(any(test, debug_assertions))]
        wait_preparation_rendezvous();
        crate::authority::commit::pipeline::consult_stage(
            execution,
            crate::authority::commit::pipeline::CommitStage::Admission,
        )?;
        self.prepare_validated_proposal_inner(execution, &runtime, proposal)
    }

    pub(crate) fn prepare_consulted_validated_proposal(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        proposal: crate::mvcc::ValidatedRelationalProposal,
    ) -> Result<crate::mvcc::PreparedRelationalCommitCandidate, TransactionCommitError> {
        let _operation = self.admit_operation()?;
        let configuration = self.binding.configuration_binding();
        let epoch = configuration.operation();
        let runtime = self.binding.runtime_snapshot_from(&epoch);
        let runtime = if execution.is_leased() {
            runtime.with_commit_work_budget(proposal.state.commit_work_budget.clone())
        } else {
            runtime
        };
        self.prepare_validated_proposal_inner(execution, &runtime, proposal)
    }

    /// Consume a prepared candidate without publishing it and release its
    /// owner-governed registration.
    /// Requestless cleanup: discarding retained resources cannot be refused by a request.
    pub fn discard_prepared_candidate(
        &self,
        candidate: crate::mvcc::PreparedRelationalCommitCandidate,
    ) -> Result<crate::mvcc::DiscardedRelationalCommitCandidate, TransactionCommitError> {
        let _operation = self.admit_operation()?;
        let runtime = self.binding.runtime_snapshot();
        self.ensure_candidate_owner(&runtime, &candidate)?;
        let discarded = crate::mvcc::DiscardedRelationalCommitCandidate::from_candidate(&candidate);
        runtime.history.record_candidate_discard(candidate.branch());
        drop(candidate);
        Ok(discarded)
    }

    fn prepare_validated_proposal_inner(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalPreparationRuntime,
        proposal: crate::mvcc::ValidatedRelationalProposal,
    ) -> Result<crate::mvcc::PreparedRelationalCommitCandidate, TransactionCommitError> {
        let runtime = runtime.select_home_contracts(
            proposal.state.validation_input.basis(),
            proposal.state.validation_input.home_target(),
            proposal.state.validation_input.recorded_result_schema(),
        )?;
        let mut proposal = runtime.revalidate_proposal_for_publication(execution, proposal)?;
        let unique_fields = std::mem::take(&mut proposal.state.unique_fields);
        let candidate = crate::authority::commit::pipeline::runtime_candidate_orchestration::prepare_consulted_authoritative_commit(
            execution,
            &runtime,
            crate::authority::commit::pipeline::AuthoritativeCommitContext::from_validated_proposal(
                proposal,
            ),
        )?;
        Ok(worth_relational_publication::internal_port::mvcc::publication::candidate::unique_field_claims::attach(
            candidate, unique_fields,
        ))
    }

    fn admit_operation(
        &self,
    ) -> Result<crate::runtime::AdmittedRelationalRuntimeOperation, TransactionCommitError> {
        let runtime = self.binding.runtime_snapshot();
        runtime.admit_operation().ok_or_else(|| {
            TransactionCommitError::publication_denied(
                crate::mvcc::RelationalPublicationDenial::OwnerUnavailable {
                    runtime_instance_id: runtime.runtime_instance_id(),
                },
            )
        })
    }

    fn ensure_candidate_owner(
        &self,
        runtime: &RelationalPreparationRuntime,
        candidate: &crate::mvcc::PreparedRelationalCommitCandidate,
    ) -> Result<(), TransactionCommitError> {
        if candidate.runtime_instance_id() == runtime.runtime_instance_id() {
            return Ok(());
        }
        Err(TransactionCommitError::conflict(
            crate::transactions::data::CommitConflict::new(
                crate::transactions::data::ConflictClass::ForeignRuntime {
                    expected_runtime_instance_id: runtime.runtime_instance_id(),
                    actual_runtime_instance_id: candidate.runtime_instance_id(),
                },
            ),
        ))
    }
}

fn attach_validation_rejection(error: TransactionCommitError) -> TransactionCommitError {
    let mut commit_log = crate::transactions::data::CommitLog::new();
    let phase = crate::transactions::data::CommitPhase::DraftPreparation;
    commit_log.begin_phase(phase);
    match &error {
        TransactionCommitError::Conflict { error, .. } => {
            commit_log.record_rejection(phase, Some(error.code()), None, error.detail());
        }
        TransactionCommitError::Publication { error, .. } => {
            commit_log.record_rejection(phase, None, Some(error.stage), error.detail.clone());
        }
        TransactionCommitError::Preparation { error, .. } => {
            commit_log.record_rejection(phase, Some(error.code()), None, error.detail());
        }
        TransactionCommitError::Interrupted { .. }
        | TransactionCommitError::Execution { .. }
        | TransactionCommitError::PublicationDenied { .. }
        | TransactionCommitError::PublicationDeferred { .. }
        | TransactionCommitError::PublicationFailed { .. } => {
            commit_log.record_rejection(phase, None, None, error.detail());
        }
        TransactionCommitError::DurabilityUnresolved { .. } => {}
    }
    error.with_commit_log(commit_log)
}

#[cfg(any(test, debug_assertions))]
static PREP_RENDEZVOUS_ARMED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(any(test, debug_assertions))]
thread_local! {
    static PREP_RENDEZVOUS: std::cell::RefCell<Option<std::sync::Arc<std::sync::Barrier>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, debug_assertions))]
fn wait_preparation_rendezvous() {
    if !PREP_RENDEZVOUS_ARMED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let barrier = PREP_RENDEZVOUS.with(|slot| slot.borrow_mut().take());
    if let Some(barrier) = barrier {
        barrier.wait();
    }
}

#[cfg(any(test, debug_assertions))]
impl RelationalPreparationPort {
    /// Inert synchronization pause hook: arms a one-shot barrier inside
    /// `prepare_consulted_branch_transaction` on the calling thread so two
    /// concurrent branch preparations synchronize mid-preparation (injects no
    /// outcome and grants no authority).
    #[doc(hidden)]
    pub(crate) fn arm_preparation_rendezvous(barrier: std::sync::Arc<std::sync::Barrier>) {
        PREP_RENDEZVOUS_ARMED.store(true, std::sync::atomic::Ordering::Release);
        PREP_RENDEZVOUS.with(|slot| {
            *slot.borrow_mut() = Some(barrier);
        });
    }
}
