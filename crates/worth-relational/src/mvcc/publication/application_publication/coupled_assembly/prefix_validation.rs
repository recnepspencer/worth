//! Judge the applied authored prefix before feature discovery observes outputs.
use super::*;
use crate::mvcc::RelationalTransactionValidationInput;
use crate::runtime::operation_control::interruption_event::RelationalInterruptionBoundary;
use worth_relational_contracts::internal_port::runtime::operation_control::RelationalOperationControlOwnerPort as _;

impl RelationalAuthoredCoupledCandidate<'_> {
    pub fn validate_authored_prefix_for_discovery(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), TransactionCommitError> {
        if self.applied_parts() != 0 {
            return Err(part::reject(
                crate::publication::data::AuthoredRetirementRefusal::UnadmittedAuthoredStage,
                self.authored_source(),
            ));
        }
        let pin = self.pin_source(execution)?;
        self.with_candidate_names(execution, pin.candidate_identity(), |names| {
            let input = RelationalTransactionValidationInput::from_transaction(self.transaction);
            let control = crate::validation::engine::InvariantPreparationControl::for_transaction(
                &input,
                execution.allocation_policy(),
                RelationalInterruptionBoundary::ProposalValidation,
            );
            let authority = self
                .runtime
                .invariant_authority()
                .with_names(names)
                .with_admission_time(input.control().admission_time())
                .with_commit_origin(input.control().commit_origin());
            let plan = self.prepared.plan.view();
            let aggregate = self
                .mutation
                .aggregate
                .as_ref()
                .map(|source| source.borrow(self.mutation.state(), self.selected));
            let version = self.identity.proposed_version_id();
            let pending = authority.begin_proposed_state(
                &self.selected,
                self.mutation.state(),
                version,
                plan,
                Some(self.identity),
                aggregate,
                execution,
                &control,
                &mut || Ok(()),
            )?;
            authority.enforce_proposed_state(
                &self.selected,
                self.mutation.state(),
                pending,
                &self.mutation.outcome.created_entities,
                version,
                plan,
                Some(self.identity),
                aggregate,
                execution,
                &control,
            )?;
            Ok(())
        })?
        .expect("the current pin supplied the authored prefix's names")
    }
}
