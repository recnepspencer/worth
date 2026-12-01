//! The original Query reservation and lineage port live with World's original
//! sibling custody, until World completes the creation and releases both.
use super::*;
use crate::domain_computation::execution_runtime::product_world::activation::registry::WorthQueryProductActivationReservation;

pub(super) struct QueryBranchCreationCompletion {
    reservation: WorthQueryProductActivationReservation,
    lineage: Option<std::sync::Arc<dyn crate::ports::ForkLineagePort>>,
    _funding: Option<worth_execution::ExecutionMemoryReservation>,
}

impl QueryBranchCreationCompletion {
    pub(super) fn new(
        request: &worth_execution::ExecutionRequest<'_, '_>,
        reservation: WorthQueryProductActivationReservation,
        lineage: Option<std::sync::Arc<dyn crate::ports::ForkLineagePort>>,
    ) -> Result<Self, WorthQueryProductBranchCreationDenial> {
        let funding = request
            .reserve_retained_memory(std::mem::size_of::<Self>() as u64)
            .map_err(WorthQueryProductBranchCreationDenial::CoordinationFunding)?;
        Ok(Self {
            reservation,
            lineage,
            _funding: funding,
        })
    }
}

impl std::fmt::Debug for QueryBranchCreationCompletion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueryBranchCreationCompletion")
            .finish_non_exhaustive()
    }
}

impl worth_runtime_world::facade::RuntimeWorldBranchCreationCompletion
    for QueryBranchCreationCompletion
{
    fn completed(
        &mut self,
        source: &worth_runtime_world::facade::ProductBranchObservation,
        destination: &worth_runtime_world::facade::ProductBranchObservation,
    ) {
        self.reservation.commit_retained(destination);
        // Taken, so a repeated completion registers the fork once.
        if let Some(lineage) = self.lineage.take() {
            lineage.register_fork(source, destination);
        }
    }
}
