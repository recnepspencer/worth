//! Access to the proposal's existing automatic group partition facts.
use super::{binding_error, AggregateInvocation, ArtifactState, TransactionCommitError};
use crate::aggregate_identity::preparation::TouchedAggregatePartitions;
use crate::validation::custom_rule::CustomInvariantReadBudget;

impl AggregateInvocation<'_> {
    pub fn name_preview_facts(
        &self,
        budget: &CustomInvariantReadBudget<'_>,
    ) -> Result<TouchedAggregatePartitions, TransactionCommitError> {
        if !self.is_logical_mutation() {
            return Ok(Default::default());
        }
        self.projection_in_custom_scope(&budget.execution())?;
        let state = self
            .source
            .owner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*state {
            ArtifactState::Ready(artifact) => Ok(artifact.facts.clone()),
            ArtifactState::Failed(error) => Err(error.clone()),
            _ => Err(binding_error(
                "aggregate naming preview lost its prepared partition facts",
            )),
        }
    }
}
