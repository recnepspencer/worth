//! Complete staged owner deletions before this round normalizes its plan.
use super::BranchBoundRelationalTransaction;
use crate::branch::SelectedRelationalBranchRead;
use crate::transactions::data::TransactionCommitError;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::branch::structural_state::StructuralStateView;
use worth_relational_mutation::internal_port::mvcc::transaction::owned_cascade;

impl BranchBoundRelationalTransaction {
    /// Stage the owned-child closure into the round's private overlay. The
    /// expansion is recomputed from the same basis each round and is empty
    /// once complete, so recorded plans replay unchanged.
    pub(crate) fn stage_owned_cascade(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &SelectedRelationalBranchRead<'_>,
    ) -> Result<(), TransactionCommitError> {
        let view = StructuralStateView::new(selected, selected.version_id());
        let expansion = owned_cascade::expand(
            execution,
            self.mutation_schema_authority().registry(),
            &view,
            self.batches(),
            self.intent.carries_identities(),
        )?;
        let Some(owned_cascade::FundedCascadeBatch {
            batch,
            memory: _memory,
        }) = expansion
        else {
            return Ok(());
        };
        if batch.intents.is_empty() {
            return Ok(());
        }
        self.push_batch(batch, execution.allocation_policy())
            .map_err(super::restage::staging)
    }
}

#[cfg(test)]
mod tests;
