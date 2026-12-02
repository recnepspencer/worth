use super::proposed_state::enforced_failure;
use crate::authority::commit::semantic_plan::meaning::RelationalSemanticPlan;
use crate::branch::selected_read::SelectedRelationalBranchRead;
use crate::runtime::RelationalPreparationRuntime;
use crate::storage::overlay::WorkingState;
use crate::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use crate::validation::custom_rule::CustomInvariantNameSource as Names;
use crate::validation::data::execution::InvariantFailureEffect;
use crate::validation::engine::InvariantExecutionResult;

pub(crate) struct PreparationInvariantAuthority<'a> {
    runtime: &'a RelationalPreparationRuntime,
    names: Option<&'a dyn Names>,
    admission_time: Option<worth_foundational::facade::CanonicalTimestamp>,
    commit_origin: crate::runtime::RelationalCommitOrigin,
}

impl RelationalPreparationRuntime {
    pub(crate) fn invariant_authority(&self) -> PreparationInvariantAuthority<'_> {
        let names = None;
        PreparationInvariantAuthority {
            runtime: self,
            names,
            admission_time: None,
            commit_origin: crate::runtime::RelationalCommitOrigin::Authored,
        }
    }
}

impl<'a> PreparationInvariantAuthority<'a> {
    /// Installed invariants read the proposal's persistent names from `names`.
    pub(crate) fn with_names(mut self, names: &'a dyn Names) -> Self {
        self.names = Some(names);
        self
    }

    /// Installed invariants observe the caller's trusted admission instant.
    pub(crate) fn with_admission_time(
        mut self,
        admitted_at: Option<worth_foundational::facade::CanonicalTimestamp>,
    ) -> Self {
        self.admission_time = admitted_at;
        self
    }

    /// Installed invariants observe the caller's declared commit origin.
    pub(crate) fn with_commit_origin(
        mut self,
        origin: crate::runtime::RelationalCommitOrigin,
    ) -> Self {
        self.commit_origin = origin;
        self
    }

    pub(crate) fn begin_proposed_state(
        &self,
        selected: &SelectedRelationalBranchRead<'_>,
        working: &WorkingState,
        version: crate::identity::data::VersionId,
        plan: RelationalSemanticPlan<'_>,
        proposal: Option<
            &crate::mvcc::validation::proposal_identity::RelationalMutationProposalIdentity,
        >,
        aggregate: Option<crate::aggregate_identity::AggregateProposalBorrow<'_>>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        control: &crate::validation::engine::InvariantPreparationControl<'_, '_>,
        prepare_sources: &mut dyn FnMut() -> Result<(), TransactionCommitError>,
    ) -> Result<crate::validation::engine::PendingProposedPass, TransactionCommitError> {
        let view = self
            .runtime
            .invariant_validation_view(selected.selected().state())
            .with_names(self.names)
            .with_admission_time(self.admission_time)
            .with_commit_origin(self.commit_origin);
        let started = super::proposed_state::begin_proposed_state(
            &view,
            selected,
            working,
            version,
            plan,
            proposal,
            aggregate,
            execution,
            control,
            prepare_sources,
        )?;
        match started {
            crate::validation::engine::StartedProposedPass::Pending(pending) => Ok(pending),
            crate::validation::engine::StartedProposedPass::Refused(result) => {
                self.admit_result(result)?;
                unreachable!("the engine only finishes a refused native prefix")
            }
        }
    }

    pub(crate) fn enforce_proposed_state(
        &self,
        selected: &SelectedRelationalBranchRead<'_>,
        working: &WorkingState,
        pending: crate::validation::engine::PendingProposedPass,
        created_entities: &crate::transactions::data::outcomes::created_entity_bindings::CommitCreatedEntityBindings,
        version: crate::identity::data::VersionId,
        plan: RelationalSemanticPlan<'_>,
        proposal: Option<
            &crate::mvcc::validation::proposal_identity::RelationalMutationProposalIdentity,
        >,
        aggregate: Option<crate::aggregate_identity::AggregateProposalBorrow<'_>>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        control: &crate::validation::engine::InvariantPreparationControl<'_, '_>,
    ) -> Result<InvariantExecutionResult, TransactionCommitError> {
        control.check()?;
        let view = self
            .runtime
            .invariant_validation_view(selected.selected().state())
            .with_names(self.names)
            .with_admission_time(self.admission_time)
            .with_commit_origin(self.commit_origin);
        let result = super::proposed_state::complete_proposed_state(
            &view,
            selected,
            working,
            pending,
            created_entities,
            version,
            plan,
            proposal,
            aggregate,
            execution,
            control,
        )?;
        self.admit_result(result)
    }

    fn admit_result(
        &self,
        result: InvariantExecutionResult,
    ) -> Result<InvariantExecutionResult, TransactionCommitError> {
        if let Some(failure) = enforced_failure(&result, InvariantFailureEffect::BlockCommit) {
            return Err(TransactionCommitError::conflict(
                failure.into_commit_conflict(),
            ));
        }
        match enforced_failure(&result, InvariantFailureEffect::BlockPublication) {
            Some(failure) => {
                Err(TransactionCommitError::publication(
                    failure.into_publication_error(
                        crate::publication::bundle::publication_status::PublicationStage::InvariantCheck,
                    ),
                ))
            }
            None => Ok(result),
        }
    }
}
