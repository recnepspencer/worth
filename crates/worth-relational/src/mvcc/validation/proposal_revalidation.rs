use crate::runtime::RelationalPreparationRuntime;
use crate::transactions::data::outcomes::commit_conflict::CommitConflict;
use crate::transactions::data::outcomes::conflict_class::ConflictClass;
use crate::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisOwnerPort as _;
use worth_relational_contracts::internal_port::transactions::data::outcomes::commit_conflict::CommitConflictOwnerPort as _;

use super::proposal_invariants::stale_validated_proposal;
use super::validated_proposal::ValidatedRelationalProposal;

impl RelationalPreparationRuntime {
    pub(crate) fn revalidate_proposal_for_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        candidate: ValidatedRelationalProposal,
    ) -> Result<ValidatedRelationalProposal, TransactionCommitError> {
        #[cfg(test)]
        crate::mvcc::transaction::split_contacts::revalidation();

        // Another runtime's authority is foreign before any epoch comparison:
        // its epochs and inventories never describe this receiver.
        self.ensure_validated_proposal_runtime(&candidate)?;
        if !candidate
            .state
            .receiver_epoch
            .same_epoch(&self.configuration_epoch)
        {
            return Err(stale_validated_proposal(
                "validated mutation belongs to an obsolete receiver epoch",
            ));
        }
        let same_execution = match (
            &candidate.state.execution_contracts,
            &self.execution_contracts,
        ) {
            (None, None) => true,
            (Some(before), Some(now)) => std::sync::Arc::ptr_eq(before, now),
            (None, Some(_)) | (Some(_), None) => false,
        };
        if !same_execution {
            return Err(stale_validated_proposal(
                "validated mutation belongs to another root execution inventory",
            ));
        }
        if let Some(step) = candidate.state.validation_input.home_step()
            && !candidate
                .state
                .caller_association
                .as_ref()
                .is_some_and(|association| step.admits_association(association.as_bytes()))
        {
            return Err(stale_validated_proposal(
                "Home target has no exact original World association",
            ));
        }
        if candidate.state.custom_invariant_generation
            != self.schema_contract_runtime.custom_invariant_generation
        {
            return Err(stale_validated_proposal(
                "validated mutation belongs to an obsolete custom-invariant generation",
            ));
        }
        let branch = candidate.state.validation_input.basis().identity();
        if !candidate.state.unique_fields.is_empty()
            && let Some(cell) = self.history.branch_cell(branch.branch_id())
            && cell.identity() == branch
            && let Some(head) = cell.root()
        {
            worth_relational_publication::internal_port::mvcc::publication::unique_field_admission::admit(
                execution, &self.index_definitions, branch.branch_id(), &head,
                &candidate.state.unique_fields,
            ).map_err(TransactionCommitError::from)?;
        }
        self.ensure_validated_proposal_branch_is_current(&candidate)?;
        Ok(candidate)
    }

    fn ensure_validated_proposal_runtime(
        &self,
        candidate: &ValidatedRelationalProposal,
    ) -> Result<(), TransactionCommitError> {
        let actual = candidate
            .state
            .validation_input
            .basis()
            .identity()
            .runtime_instance_id();
        if actual != self.runtime_instance_id() {
            return Err(TransactionCommitError::conflict(CommitConflict::new(
                ConflictClass::ForeignRuntime {
                    expected_runtime_instance_id: self.runtime_instance_id(),
                    actual_runtime_instance_id: actual,
                },
            )));
        }
        Ok(())
    }

    fn ensure_validated_proposal_branch_is_current(
        &self,
        candidate: &ValidatedRelationalProposal,
    ) -> Result<(), TransactionCommitError> {
        let binding = candidate.state.validation_input.basis();
        if !binding.is_current() {
            return Err(stale_validated_proposal(
                "validated mutation branch binding is no longer current",
            ));
        }
        let Some(cell) = self
            .history
            .branch_cell(candidate.state.validation_input.target_branch())
        else {
            return Err(stale_validated_proposal(
                "validated mutation branch is no longer registered",
            ));
        };
        if cell.identity() != binding.identity()
            || cell.observation() != *binding.reference()
            || cell.truth_version() != candidate.state.validated_against_branch_version
        {
            return Err(stale_validated_proposal(
                "validated mutation no longer matches the current branch reference",
            ));
        }
        Ok(())
    }
}
