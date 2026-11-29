//! Replace a coalesced ordinary authoring body while retaining native savepoints.
use super::{BranchBoundRelationalTransaction, DetachedRelationalTransactionOverlay, RelationalTransactionFootprint};
use crate::transactions::data::{TransactionCommitError, WorkerIntentBatch};
use worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::origin_denial;
use worth_relational_mutation::internal_port::mvcc::transaction::footprint::RelationalTransactionFootprintOwnerPort as _;
use worth_relational_contracts::internal_port::mvcc::transaction::staging::RelationalTransactionStagingDenialOwnerPort as _;

impl BranchBoundRelationalTransaction {
    /// Recognizes the exact worker body already held by this transaction.
    /// Used at handoff from scoped authoring to consuming validation.
    pub fn matches_ordinary_authoring_body(&self, batch: &WorkerIntentBatch) -> bool {
        self.is_ordinary_authoring_body()
            && (self.batches() == std::slice::from_ref(batch)
                || (self.batches().is_empty() && batch.intents.is_empty()))
    }

    /// Replace the ordinary staged authoring body as a unit. Savepoints retain
    /// their actual earlier body, including its indexed footprint.
    pub fn restage_ordinary_body(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        batch: WorkerIntentBatch,
        content: &crate::content::RelationalContentAttachments,
        policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), TransactionCommitError> {
        if !self.is_ordinary_authoring_body() {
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
        self.replace_ordinary_authoring_content(execution, content)?;
        self.replace_authoring_overlay(overlay, footprint);
        Ok(())
    }

    pub(super) fn is_ordinary_authoring_body(&self) -> bool {
        self.intent == super::RelationalTransactionIntent::ordinary()
            && self.home_step.is_none()
            && self.authored_coupling.is_none()
            && self.recorded_result_schema().is_none()
            && !self.has_direct_reads
            && self.appendix_adoption.is_none()
    }

    /// Replace attachments when handing an already-staged ordinary body to validation.
    /// A refusal preserves the transaction's previously admitted attachments.
    pub fn replace_ordinary_authoring_content(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        content: &crate::content::RelationalContentAttachments,
    ) -> Result<(), TransactionCommitError> {
        if !self.is_ordinary_authoring_body() {
            return Err(origin_denial("replacing content requires an ordinary authoring body"));
        }
        if self.content.is_empty() && content.is_empty() {
            return Ok(());
        }
        let previous = std::mem::take(&mut self.content);
        if let Err(cause) = self.attach_content(execution, content) {
            self.content = previous;
            return Err(crate::content::publication::commit_denial(cause));
        }
        Ok(())
    }
}

pub(super) fn staging(cause: super::RelationalTransactionStagingDenial) -> TransactionCommitError {
    cause.into_conflict().into()
}
