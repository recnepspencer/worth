//! Live predicate custody for a proposal against an observed World parent.
use super::WorthQueryPrimaryGraphProvider;
use crate::domain_computation::primary_graph::live_delivery::WorthQueryLiveAdmissionDenial;
use crate::ports::PredicatePreparationFactoryPort;
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::ProductBranchObservation;

impl WorthQueryPrimaryGraphProvider {
    /// The caller holds the factory across Native validation and promotes only
    /// the actual accepted round. Native borrows it and retains weak receipts.
    pub fn begin_predicate_preparation(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        observation: &ProductBranchObservation,
    ) -> Result<Option<Box<dyn PredicatePreparationFactoryPort>>, WorthQueryLiveAdmissionDenial>
    {
        let Some(views) = self
            .managed_views_execution()
            .filter(|views| views.has_predicate_routing())
        else {
            return Ok(None);
        };
        let fence = self
            .live_delivery
            .begin_predicate_preparation(execution, observation)?;
        Ok(Some(views.begin_predicate_preparation(
            execution,
            observation,
            fence,
        )?))
    }
}
