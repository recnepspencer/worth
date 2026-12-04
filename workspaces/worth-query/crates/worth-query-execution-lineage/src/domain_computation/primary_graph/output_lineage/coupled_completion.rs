//! Hot completion custody for an already performed coupled producer.
use super::*;
use crate::domain_computation::primary_graph::{
    application_attempt::WorthQueryApplicationLandedCommit,
    application_query::AppliedSourcePublication, WorthQueryApplicationCommitReceipt,
};
use crate::domain_computation::primary_graph::{
    application_query, WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
};
trait CoupledCompletionBacking: Send + Sync {
    fn as_cells(&self) -> &worth_execution::ExecutionArray<CoupledCompletionCells>;
}

impl CoupledCompletionBacking for worth_execution::ExecutionArray<CoupledCompletionCells> {
    fn as_cells(&self) -> &worth_execution::ExecutionArray<CoupledCompletionCells> {
        self
    }
}

#[derive(Clone)]
pub struct CoupledOutputCompletion {
    source: AppliedSourcePublication,
    receipt: Arc<dyn CoupledCompletionBacking>,
}
struct CoupledCompletionCells {
    receipt: std::sync::Mutex<Option<WorthQueryApplicationLandedCommit>>,
    // The lineage owner retains this completion inside the same record cell.
    // This backlink is consulted only during its canonical publication join.
    lineage: OnceLock<std::sync::Weak<OnceLock<RecordedOutput>>>,
}
impl CoupledOutputCompletion {
    fn cells(&self) -> &worth_execution::ExecutionArray<CoupledCompletionCells> {
        CoupledCompletionBacking::as_cells(&*self.receipt)
    }

    pub fn same_writer(&self, other: &Self) -> bool {
        std::ptr::eq(self.cells(), other.cells())
    }
    pub fn bind_lineage(&self, slot: &PreparedOutputLineageSlot) {
        assert!(self.cells()[0]
            .lineage
            .set(Arc::downgrade(&slot.record_cell))
            .is_ok());
    }
    pub fn settled_consumption(
        &self,
        selected: worth_relational::facade::runtime::PositionedRelationalSnapshot,
        role: &str,
        entity: worth_relational::facade::identity::EntityId,
    ) -> crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence
{
        let cell = self.cells()[0]
            .lineage
            .get()
            .and_then(std::sync::Weak::upgrade)
            .expect("canonical publication retains the actual lineage owner");
        let record = cell
            .get()
            .expect("an earlier canonical participant recorded its authentic settlement");
        assert_eq!(
            record.correspondence.active_entity_for_role(role),
            Some(entity)
        );
        crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence::settled(
            record.computation_source, Arc::clone(&record.settlement_identity),
            record.observed_source_facts().and_then(|facts| facts.for_comparison()),
            std::sync::Arc::clone(&record.consumed_outputs), record.verification_requirement(),
            record.native_output_witness_cell().map(Arc::clone), selected,
        )
    }

    pub fn prepare(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: AppliedSourcePublication,
    ) -> Result<Self, WorthQueryOutputDemandDenial> {
        let map = |cause| {
            match cause {
            worth_execution::ExecutionRequestArrayDenial::Request(cause) => WorthQueryOutputDemandDenial::new(WorthQueryOutputDemandDenialKind::ExecutionRequest(crate::domain_computation::primary_graph::application_contribution::execution_denial::advancement_scope_stop(cause)), "coupled completion custody"),
            worth_execution::ExecutionRequestArrayDenial::Allocation(_) => WorthQueryOutputDemandDenial::new(WorthQueryOutputDemandDenialKind::RetentionBudgetExceeded, "coupled completion custody"),
        }
        };
        let mut receipt =
            worth_execution::ExecutionRequestArrayBuilder::allocate(*execution, 1).map_err(map)?;
        receipt
            .push(CoupledCompletionCells {
                receipt: std::sync::Mutex::new(None),
                lineage: OnceLock::new(),
            })
            .map_err(map)?;
        Ok(Self {
            source,
            receipt: Arc::new(receipt.seal().map_err(map)?),
        })
    }
    pub fn completed_receipt(
        &self,
        settlement: &Arc<RecordedSettlementIdentity>,
    ) -> Option<WorthQueryApplicationCommitReceipt> {
        let guard = self.cells()[0]
            .receipt
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let WorthQueryApplicationLandedCommit::Live { receipt } = guard.as_ref()? else {
            return None;
        };
        receipt
            .exact_output_settlement()
            .filter(|identity| Arc::ptr_eq(identity, settlement))?;
        Some(receipt.clone())
    }
    fn receipt_for_source(
        &self,
        identity: Option<RecordedSourceIdentity>,
        runtime: worth_query_execution_contracts::facade::WorthQueryRuntimeSourceIdentity,
        checkpoint: application_query::WorthQueryCheckpointSourceIdentity,
        settlement: &Arc<RecordedSettlementIdentity>,
    ) -> Option<WorthQueryApplicationCommitReceipt> {
        if !identity?.matches_current(runtime, checkpoint) {
            return None;
        }
        self.completed_receipt(settlement)
    }
    fn receipt_for_observed_source<Query>(
        &self,
        identity: Option<RecordedSourceIdentity>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &application_query::WorthQueryObservedSource<Query>,
        settlement: &Arc<RecordedSettlementIdentity>,
    ) -> Result<
        Option<WorthQueryApplicationCommitReceipt>,
        worth_relational::facade::transactions::RelationalExecutionDenialCause,
    > {
        let Some(receipt) = self.completed_receipt(settlement) else {
            return Ok(None);
        };
        let exact = identity.is_some_and(|identity| {
            identity.matches_current(source.idempotency_identity(), source.checkpoint_identity())
        });
        if exact || self.source.matches_published_source(execution, source)? {
            Ok(Some(receipt))
        } else {
            Ok(None)
        }
    }
    pub fn source(&self) -> &AppliedSourcePublication {
        &self.source
    }
    pub fn complete(&self, receipt: WorthQueryApplicationLandedCommit) {
        let mut slot = self.cells()[0]
            .receipt
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            slot.is_none(),
            "one actual managed completion for the coupled writer"
        );
        *slot = Some(receipt);
    }
    pub fn detach_receipt_for_home_retirement(
        &self,
    ) -> Result<Option<WorthQueryApplicationLandedCommit>, ()> {
        let mut slot = self.cells()[0].receipt.try_lock().map_err(|_| ())?;
        Ok(slot.take())
    }
    pub fn restore_receipt_after_refused_home_retirement(
        &self,
        receipt: WorthQueryApplicationLandedCommit,
    ) {
        let mut slot = self.cells()[0]
            .receipt
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            slot.is_none(),
            "restored coupled receipt must not overwrite a live completion"
        );
        *slot = Some(receipt);
    }
}

impl WorthQueryApplicationOutputLineage {
    pub fn detach_coupled_completion_receipts_for_home_retirement(
        &self,
    ) -> Result<Vec<(CoupledOutputCompletion, WorthQueryApplicationLandedCommit)>, ()> {
        let mut detached = Vec::new();
        for occurrences in self.by_source.values() {
            for generations in occurrences.values() {
                for cells in generations.values() {
                    for cell in cells {
                        if let Some(recorded) = cell.get()
                            && let Some(completion) = &recorded.coupled_completion
                        {
                            match completion.detach_receipt_for_home_retirement() {
                                Ok(Some(landed)) => {
                                    detached.push((completion.clone(), landed));
                                }
                                Ok(None) => {}
                                Err(()) => {
                                    for (prior, landed) in detached {
                                        prior.restore_receipt_after_refused_home_retirement(landed);
                                    }
                                    return Err(());
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(detached)
    }
}
impl input_cutoff::RetainedInputCutoffCandidate {
    pub fn completed_coupled_receipt<Query>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &application_query::WorthQueryObservedSource<Query>,
    ) -> Result<
        Option<WorthQueryApplicationCommitReceipt>,
        worth_relational::facade::transactions::RelationalExecutionDenialCause,
    > {
        let recorded = self.recorded();
        let Some(completion) = &recorded.coupled_completion else {
            return Ok(None);
        };
        completion.receipt_for_observed_source(
            recorded.source_identity,
            execution,
            source,
            &recorded.settlement_identity,
        )
    }
}

impl current_output::retained_candidates::WorthQueryRetainedOutputCandidate {
    pub fn completed_coupled_receipt_for_source<Query>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &application_query::WorthQueryObservedSource<Query>,
    ) -> Result<
        Option<WorthQueryApplicationCommitReceipt>,
        worth_relational::facade::transactions::RelationalExecutionDenialCause,
    > {
        let Some(completion) = &self.coupled_completion else {
            return Ok(None);
        };
        completion.receipt_for_observed_source(
            self.source_identity,
            execution,
            source,
            &self.settlement_identity,
        )
    }
    pub fn matches_published_source<Query>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &application_query::WorthQueryObservedSource<Query>,
    ) -> Result<bool, worth_relational::facade::transactions::RelationalExecutionDenialCause> {
        let Some(completion) = &self.coupled_completion else {
            return Ok(false);
        };
        if completion
            .completed_receipt(&self.settlement_identity)
            .is_none()
        {
            return Ok(false);
        }
        completion
            .source
            .matches_published_source(execution, source)
    }

    pub fn completed_coupled_receipt(
        &self,
        runtime: worth_query_execution_contracts::facade::WorthQueryRuntimeSourceIdentity,
        checkpoint: application_query::WorthQueryCheckpointSourceIdentity,
    ) -> Option<WorthQueryApplicationCommitReceipt> {
        self.coupled_completion.as_ref()?.receipt_for_source(
            self.source_identity,
            runtime,
            checkpoint,
            &self.settlement_identity,
        )
    }
}
