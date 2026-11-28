//! Replace a coalesced ordinary authoring body while retaining native savepoints.
use super::{BranchBoundRelationalTransaction, DetachedRelationalTransactionOverlay, RelationalTransactionFootprint};
use crate::transactions::data::{TransactionCommitError, WorkerIntentBatch};
use worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::origin_denial;
use worth_relational_mutation::internal_port::mvcc::transaction::footprint::RelationalTransactionFootprintOwnerPort as _;
use worth_relational_contracts::internal_port::mvcc::transaction::staging::RelationalTransactionStagingDenialOwnerPort as _;

impl BranchBoundRelationalTransaction {
    /// Replace the ordinary staged authoring body as a unit. Savepoints retain
    /// their actual earlier body, including its indexed footprint.
    pub fn restage_ordinary_body(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        batch: WorkerIntentBatch,
        content: &crate::content::RelationalContentAttachments,
        policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), TransactionCommitError> {
        if self.intent != super::RelationalTransactionIntent::ordinary()
            || self.home_step.is_some()
            || self.authored_coupling.is_some()
            || self.recorded_result_schema().is_some()
            || self.has_direct_reads
            || self.appendix_adoption.is_some()
        {
            return Err(origin_denial(
                "restaging requires an ordinary body without direct transaction reads",
            ));
        }
        self.admit_materialization_batch(&batch).map_err(staging)?;
        let mut overlay = DetachedRelationalTransactionOverlay::default();
        let footprint = RelationalTransactionFootprint::for_basis(self.basis());
        let (index, footprint) = overlay
            .prepare_stage(&batch, &footprint, policy)
            .map_err(staging)?;
        overlay.reserve_input_directory().map_err(staging)?;
        overlay.stage(batch, index);
        policy
            .check_live()
            .map_err(super::RelationalTransactionStagingDenial::from)
            .map_err(staging)?;
        self.replace_content_for_authoring(execution, content)?;
        self.replace_authoring_overlay(overlay, footprint);
        Ok(())
    }

    fn replace_content_for_authoring(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        content: &crate::content::RelationalContentAttachments,
    ) -> Result<(), TransactionCommitError> {
        let previous = std::mem::take(&mut self.content);
        if let Err(cause) = self.attach_content(execution, content) {
            self.content = previous;
            return Err(crate::content::publication::commit_denial(cause));
        }
        Ok(())
    }
}

fn staging(cause: super::RelationalTransactionStagingDenial) -> TransactionCommitError {
    cause.into_conflict().into()
}
