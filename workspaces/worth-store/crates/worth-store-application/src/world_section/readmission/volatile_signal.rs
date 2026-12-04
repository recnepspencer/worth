use super::WorldReadmittedApplicationHome;
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::ProductBranchObservation;
use worth_signal::facade::{
    branch::AdmittedSignalBranchBasis,
    durability::{SignalDurableAdvanceDenial, SignalDurableSourceDenial},
    ClockAdvanceRequest, NodeId, ReadyTemporalWake, ScheduledTemporalWake,
};

impl<D, I, E, Ctx, T> WorldReadmittedApplicationHome<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Deliver a sample to the exact selected Signal owner without a World publication.
    pub fn update_volatile_signal_input(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: &ProductBranchObservation,
        node: NodeId,
        value: u64,
    ) -> Result<ScheduledTemporalWake, SignalDurableAdvanceDenial> {
        let basis = self.live_signal_basis(branch)?;
        if let Some(owner) = &self.standalone_signal {
            return owner
                .mutation_port()
                .update_volatile_input(execution, basis, node, value);
        }
        let assembly = self
            .composition
            .as_ref()
            .and_then(|composition| composition.conditional.as_ref())
            .ok_or(SignalDurableAdvanceDenial::OwnerUnavailable)?;
        assembly
            .signal_owner()
            .mutation_port()
            .update_volatile_input(execution, basis, node, value)
    }

    /// Poll the source's freshness wake on its Signal clock without a World publication.
    pub fn take_volatile_signal_wake(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: &ProductBranchObservation,
        node: NodeId,
        advance: ClockAdvanceRequest,
    ) -> Result<Option<ReadyTemporalWake>, SignalDurableAdvanceDenial> {
        let basis = self.live_signal_basis(branch)?;
        if let Some(owner) = &self.standalone_signal {
            return owner
                .mutation_port()
                .take_volatile_input_wake(execution, basis, node, advance);
        }
        let assembly = self
            .composition
            .as_ref()
            .and_then(|composition| composition.conditional.as_ref())
            .ok_or(SignalDurableAdvanceDenial::OwnerUnavailable)?;
        assembly
            .signal_owner()
            .mutation_port()
            .take_volatile_input_wake(execution, basis, node, advance)
    }

    fn live_signal_basis<'a>(
        &self,
        branch: &'a ProductBranchObservation,
    ) -> Result<&'a AdmittedSignalBranchBasis, SignalDurableAdvanceDenial> {
        let metadata = self
            .world()
            .branch_port()
            .installed_product_branch(branch.branch_identity().name().as_str())
            .map_err(|_| SignalDurableAdvanceDenial::OwnerUnavailable)?;
        if !metadata.is_some_and(|current| {
            !current.is_archived()
                && current.lifecycle_incarnation() == branch.lifecycle_incarnation()
                && current.selected_commit() == branch.selected_commit()
        }) {
            return Err(SignalDurableAdvanceDenial::Source(
                SignalDurableSourceDenial::DescriptorMismatch,
            ));
        }
        Ok(branch.basis().signal_basis())
    }
}
