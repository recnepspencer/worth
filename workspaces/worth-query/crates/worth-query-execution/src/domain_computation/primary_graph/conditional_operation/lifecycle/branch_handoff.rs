//! A retired product occurrence releases its process-local conditional custody.
use super::installed_operation::ConditionalHandoffBridge;
use super::predecessor_custody::wakes_disposable_metered;
use super::WorthQueryInstalledTemporalOperation;
use worth_execution::ExecutionRequest;
use worth_runtime_bridge::facade::BridgeConditionalDenial;
use worth_runtime_world::facade::ProductBranchIncarnation;

pub(in crate::domain_computation::primary_graph) trait RetiredConditionalCustody:
    Send + Sync
{
    fn release_occurrence(
        &self,
        request: &ExecutionRequest<'_, '_>,
        occurrence: ProductBranchIncarnation,
        owner: &worth_query_execution_contracts::facade::ConditionalOwner,
    ) -> Result<(), BridgeConditionalDenial>;
}

impl<Binding, Reconstruction, Operation, Clock, Input>
    WorthQueryInstalledTemporalOperation<Binding, Reconstruction, Operation, Clock, Input>
{
    pub(super) fn release_retired_occurrence(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        occurrence: ProductBranchIncarnation,
        bridge: &ConditionalHandoffBridge<'_>,
    ) -> Result<(), BridgeConditionalDenial> {
        if let Some(active) = &self.active_affinity
            && active.identity().lifecycle_incarnation() == occurrence
        {
            require_disposable(execution, &self.retained_wakes)?;
            if let Some(clock) = &self.managed_clock
                && clock.is_live()
            {
                close_clock(bridge, active, clock)?;
            }
            self.managed_clock = None;
            self.active_affinity = None;
            self.retained_wakes.clear();
            self.pending_invalidations =
                worth_runtime_bridge::facade::BridgePendingGranularInvalidations::empty();
            self.reconstructed_intents.clear();
            self.reconstruction_work = Default::default();
            self.authoritative_commit_cursor = None;
            self.bootstrap_commit_catch_up_pending = true;
            self.commit_watch = Default::default();
        }
        let mut denied = None;
        self.inactive_bindings.retain(|_, binding| {
            if binding.affinity.identity().lifecycle_incarnation() != occurrence {
                return true;
            }
            let release = require_disposable(execution, &binding.retained_wakes).and_then(|()| {
                if !binding.managed_clock.is_live() {
                    return Ok(());
                }
                close_clock(bridge, &binding.affinity, &binding.managed_clock)
            });
            match release {
                Ok(()) => false,
                Err(cause) => {
                    denied = Some(cause);
                    true
                }
            }
        });
        denied.map_or(Ok(()), Err)
    }
}

fn require_disposable(
    execution: &ExecutionRequest<'_, '_>,
    wakes: &[super::super::signal_decision_reentry::WorthQueryRetainedConditionalWake],
) -> Result<(), BridgeConditionalDenial> {
    if wakes_disposable_metered(execution, wakes) {
        Ok(())
    } else {
        Err(BridgeConditionalDenial::operation_route_refused(
            "the retired occurrence still owns conditional wake custody",
        ))
    }
}

fn close_clock(
    bridge: &ConditionalHandoffBridge<'_>,
    affinity: &super::evaluation_affinity::WorthQueryConditionalEvaluationAffinity,
    clock: &worth_runtime_bridge::facade::BridgeManagedClockBinding,
) -> Result<(), BridgeConditionalDenial> {
    bridge
        .with_view(affinity.signal_basis().signal_basis(), |view| {
            view.close_managed_clock(clock)
        })?
        .map(|_| ())
        .map_err(|cause| BridgeConditionalDenial::operation_route_refused(format!("{cause:?}")))
}
