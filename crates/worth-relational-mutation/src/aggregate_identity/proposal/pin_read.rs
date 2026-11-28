//! A candidate pin read prepares the projection only, never a consequence plan.
use super::*;
use worth_relational_contracts::internal_port::transactions::data::primitives::TransactionId;

impl AggregateProposal {
    fn pin_projection(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        selected: &SelectedRelationalBranchRead<'_>,
        after: &WorkingState,
        transaction: TransactionId,
    ) -> Result<Arc<AggregateProjection>, TransactionCommitError> {
        if transaction != self.identity.transaction_id() {
            return Err(binding_error(
                "aggregate proposal business plan affinity differs",
            ));
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*state {
            ArtifactState::Ready(artifact) => return Ok(Arc::clone(&artifact.projection)),
            ArtifactState::Consumed(projection) | ArtifactState::Projected(projection) => {
                return Ok(Arc::clone(projection));
            }
            ArtifactState::Failed(error) => return Err(error.clone()),
            ArtifactState::Uninitialized => {}
        }
        let changes = self
            .changes
            .as_ref()
            .ok_or_else(|| binding_error("physical maintenance reads stored logical truth"))?;
        match super::super::preparation::prepare(
            execution,
            None,
            &self.authority,
            selected,
            after,
            super::super::preparation::BusinessPlan::Transaction(transaction),
            changes,
            self.identity.proposed_version_id(),
            self.identity.commit_id(),
        ) {
            Ok(artifact) => {
                let projection = Arc::clone(&artifact.projection);
                *state = ArtifactState::Projected(Arc::clone(&projection));
                Ok(projection)
            }
            Err(error) => {
                *state = ArtifactState::Failed(error.clone());
                Err(error)
            }
        }
    }
}

impl AggregateProposalBorrow<'_> {
    /// The candidate read at a coupled pin. It takes the business plan's
    /// transaction id and nothing else of the commands.
    pub fn candidate_read(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        transaction: TransactionId,
    ) -> Result<super::super::AggregateCandidateRead, TransactionCommitError> {
        let projection =
            self.owner
                .pin_projection(execution, &self.selected, self.after, transaction)?;
        Ok(super::super::AggregateCandidateRead::new(
            projection,
            Arc::clone(self.owner.selected.state().root()),
            self.owner.selected.version_id(),
        ))
    }
}

/// The aggregate projection of a chain read is prepared only on aggregate
/// access. The retracted graph may be transiently open elsewhere in the
/// assembly, where no aggregate was requested.
pub struct RetractedAggregateRead {
    proposal: AggregateProposal,
    state: WorkingState,
}

impl RetractedAggregateRead {
    pub fn new(proposal: AggregateProposal, state: WorkingState) -> Self {
        Self { proposal, state }
    }

    pub(in crate::internal_port::aggregate_identity) fn before(
        &self,
    ) -> (
        &Arc<worth_relational_branch::internal_port::branch::root::RelationalBranchRoot>,
        worth_relational_contracts::internal_port::identity::data::primitives::VersionId,
    ) {
        let selected = &self.proposal.selected;
        (selected.state().root(), selected.version_id())
    }

    pub(in crate::internal_port::aggregate_identity) fn projection(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        contract: &AggregateIdentityContractDeclaration,
        work: &mut super::super::funding::AggregateWork<'_, '_, '_, '_>,
    ) -> super::super::funding::BuildResult<Option<super::super::projection::ChangedProjection>>
    {
        use super::super::{
            cohorts::{self, Cohorts},
            consequence_plan,
        };
        use crate::validation::engine::state_view::InvariantStateView;
        use worth_relational_storage::internal_port::storage::overlay::access::OverlayStateView;
        let proposal = &self.proposal;
        let selected = proposal.borrow_retained(&self.state).selected;
        let before = InvariantStateView::new(&selected, selected.version_id());
        let overlay = OverlayStateView::new(&selected, &self.state);
        let after = InvariantStateView::new(&overlay, proposal.identity.proposed_version_id());
        let registry = proposal.authority.registry();
        let change = cohorts::collect(
            execution,
            contract,
            registry,
            &before,
            &after,
            proposal.changes.as_ref().expect("retracted business image"),
            work,
        )?;
        let Some(Cohorts::Unnamed(cohorts)) = change else {
            return Ok(None);
        };
        consequence_plan::append(
            &mut consequence_plan::ConsequencePlan::default(),
            contract,
            registry,
            proposal.identity.commit_id(),
            cohorts,
            &after,
            work,
        )
        .map(Some)
    }
}

impl std::fmt::Debug for RetractedAggregateRead {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RetractedAggregateRead")
            .finish_non_exhaustive()
    }
}
