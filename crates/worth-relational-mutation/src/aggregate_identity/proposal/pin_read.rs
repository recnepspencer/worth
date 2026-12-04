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
            self.owner
                .changes
                .as_ref()
                .is_some_and(|changes| changes.has_entity_deletions),
        ))
    }
}

/// The aggregate projection of a chain read is prepared only on aggregate
/// access. The retracted graph may be transiently open elsewhere in the
/// assembly, where no aggregate was requested.
pub struct RetractedAggregateRead {
    before: worth_relational_contracts::internal_port::ThreadSafeArc<
        worth_relational_branch::internal_port::branch::root::RelationalBranchRoot,
    >,
    version: crate::contracts::identity::data::primitives::VersionId,
    occurrence: crate::contracts::history::data::coordinates::CommitId,
    has_entity_deletions: bool,
}

impl RetractedAggregateRead {
    pub fn new(
        selected: &SelectedRelationalBranchState,
        identity: &RelationalMutationProposalIdentity,
        has_entity_deletions: bool,
    ) -> Self {
        Self {
            before: Arc::clone(selected.state().root()).into(),
            version: selected.version_id(),
            occurrence: identity.commit_id(),
            has_entity_deletions,
        }
    }

    pub(in crate::internal_port::aggregate_identity) fn before(
        &self,
    ) -> (
        &worth_relational_contracts::internal_port::ThreadSafeArc<
            worth_relational_branch::internal_port::branch::root::RelationalBranchRoot,
        >,
        crate::contracts::identity::data::primitives::VersionId,
    ) {
        (&self.before, self.version)
    }

    pub(in crate::internal_port::aggregate_identity) fn projection(
        &self,
        after: &crate::validation::engine::state_view::InvariantStateView<'_>,
        contract: &AggregateIdentityContractDeclaration,
        member: &crate::contracts::graph_member::key::NativeMemberKey,
        mark_unavailable: &dyn Fn(crate::contracts::identity::data::record_ids::EntityId),
        work: &mut super::super::funding::AggregateWork<'_, '_, '_, '_>,
    ) -> super::super::funding::BuildResult<ScopedProjection> {
        use super::super::{cohorts::scoped, consequence_plan};
        use crate::validation::engine::state_view::InvariantStateView;
        use worth_relational_branch::internal_port::branch::root::RelationalBranchRootState;
        let root = RelationalBranchRootState::new(self.before.to_arc());
        let before = InvariantStateView::new(&root, self.version);
        let registry = self.before.schema_authority().registry();
        match scoped::collect(
            contract,
            registry,
            &before,
            after,
            member,
            self.has_entity_deletions,
            mark_unavailable,
            work,
        )? {
            scoped::ScopedCohorts::Unchanged(members) => Ok(ScopedProjection::Unchanged(members)),
            scoped::ScopedCohorts::Changed(cohorts) => consequence_plan::append(
                &mut consequence_plan::ConsequencePlan::default(),
                contract,
                registry,
                self.occurrence,
                cohorts,
                after,
                work,
            )
            .map(ScopedProjection::Changed),
        }
    }
}

pub(in crate::internal_port::aggregate_identity) enum ScopedProjection {
    Unchanged(std::collections::BTreeSet<crate::contracts::graph_member::key::NativeMemberKey>),
    Changed(super::super::projection::ChangedProjection),
}

impl std::fmt::Debug for RetractedAggregateRead {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RetractedAggregateRead")
            .finish_non_exhaustive()
    }
}
