//! Only admitted retained influence may classify actual canonical managed history.
use super::CapturedManagedInfluence;
use worth_execution::ExecutionRequest;
use worth_query_execution_contracts::facade::ManagedHistoryRelevanceDenial;
use worth_relational::facade::{
    history::{
        RelationalAuthoredManagedSourceImpact, RelationalAuthoredWriteDenial,
        RelationalAuthoredWriteOccurrence,
    },
    runtime::RelationalRuntime,
};

impl CapturedManagedInfluence {
    pub fn history_impact(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        occurrence: &RelationalAuthoredWriteOccurrence,
    ) -> Result<RelationalAuthoredManagedSourceImpact, ManagedHistoryRelevanceDenial> {
        execution.consult().map_err(|cause| {
            ManagedHistoryRelevanceDenial::Native(RelationalAuthoredWriteDenial::Request(cause))
        })?;
        if !self.authority.admits(&self.proof) {
            return Err(ManagedHistoryRelevanceDenial::Native(
                RelationalAuthoredWriteDenial::UnsupportedManagedSourceSelector,
            ));
        }
        self.support.history_impact(runtime, execution, occurrence)
    }
    /// The caller has left every Native/runtime/attempt gate.
    pub fn history_relevant(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        impact: RelationalAuthoredManagedSourceImpact,
    ) -> Result<bool, ManagedHistoryRelevanceDenial> {
        execution.consult().map_err(|cause| {
            ManagedHistoryRelevanceDenial::Native(RelationalAuthoredWriteDenial::Request(cause))
        })?;
        if !self.authority.admits(&self.proof) {
            return Err(ManagedHistoryRelevanceDenial::Native(
                RelationalAuthoredWriteDenial::UnsupportedManagedSourceSelector,
            ));
        }
        self.support.history_relevant(execution, impact)
    }
}
