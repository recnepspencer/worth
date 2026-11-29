//! Attach a Signal observer to this selected product's admitted clock lane.
use super::{ApplicationSchema, WorthQueryConditionalClockObservationPort};
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_runtime_bridge::facade::{
    BridgeConditionalDenial, BridgeManagedSignalSubscription,
    BridgeManagedSignalSubscriptionDenial, BridgeManagedSignalSubscriptionOptions,
};

#[derive(Debug)]
pub enum WorthQueryConditionalSignalSubscriptionDenial {
    Bridge(BridgeConditionalDenial),
    Product(super::super::installation::WorthQueryConditionalRuntimeInstallationDenial),
    Subscription(BridgeManagedSignalSubscriptionDenial),
    ClockUnavailable,
}

impl<Schema, Node, Clock> WorthQueryConditionalClockObservationPort<'_, Schema, Node, Clock>
where
    Schema: ApplicationSchema,
{
    pub fn subscribe_signal(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        options: BridgeManagedSignalSubscriptionOptions,
    ) -> Result<BridgeManagedSignalSubscription, WorthQueryConditionalSignalSubscriptionDenial>
    {
        use WorthQueryConditionalSignalSubscriptionDenial as Denial;
        let basis = crate::basis::WorthQueryProductBranchReadIdentity::from_observation(
            self.truth.product().observation(),
        );
        let owner = self
            .runtime
            .inner
            .runtime
            .bridge_ref()
            .conditional_operations();
        let bridge = owner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        bridge
            .with_view(self.truth.signal_basis(), |view| {
                let mut operation = self.operation.lock_operation();
                operation
                    .select_product_binding(execution, &view, self.runtime, &self.truth)
                    .map_err(Denial::Product)?;
                operation
                    .selected_clock(&basis)
                    .ok_or(Denial::ClockUnavailable)?
                    .subscribe_signal(execution, options)
                    .map_err(Denial::Subscription)
            })
            .map_err(Denial::Bridge)?
    }
}
