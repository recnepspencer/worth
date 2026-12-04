use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;

use super::WorthQuerySelectedProductOperation;
use crate::domain_computation::execution_runtime::product_world::{
    WorthQueryPerformedRelationalProductChange,
    WorthQueryPerformedRelationalProductChangeDeliveryDenial,
    WorthQueryPerformedRelationalProductChangeDeliveryDenialKind,
    WorthQueryPerformedRelationalProductChangeDeliveryOutcome,
};
use crate::domain_computation::primary_graph::conditional_operation::WorthQueryConditionalClockHandle;

impl<'runtime, Schema: ApplicationSchema> WorthQuerySelectedProductOperation<'runtime, Schema> {
    /// Delivers the unique Relational patch retained by a fresh application
    /// publication to one admitted conditional dependency.
    pub fn deliver_relational_change_to_conditional<Node, Clock>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,

        handle: &WorthQueryConditionalClockHandle<Schema, Node, Clock>,
        dependency_ordinal: usize,
        change: WorthQueryPerformedRelationalProductChange,
    ) -> Result<
        WorthQueryPerformedRelationalProductChangeDeliveryOutcome,
        WorthQueryPerformedRelationalProductChangeDeliveryDenial,
    > {
        use WorthQueryPerformedRelationalProductChangeDeliveryDenialKind as Kind;

        let request_execution = match execution_request_for(
            phase,
            self.application().inner.runtime.product_runtime_ref(),
        ) {
            Ok(request) => request,
            Err(cause) => {
                return Err(
                    WorthQueryPerformedRelationalProductChangeDeliveryDenial::new(
                        Kind::ExecutionRequest(cause.into()),
                        "delivery phase belongs to another installed runtime",
                        change,
                    ),
                );
            }
        };
        let execution = &request_execution;
        if change.product_branch_identity() != self.product().branch_identity()
            || change.product_commit() != self.product().selected_commit()
        {
            return Err(
                WorthQueryPerformedRelationalProductChangeDeliveryDenial::new(
                    Kind::ForeignProductOccurrence,
                    "performed product change does not belong to the selected product occurrence",
                    change,
                ),
            );
        }
        let truth = match crate::domain_computation::primary_graph::conditional_operation::WorthQueryConditionalTruthBasis::retain_selected(execution, self.inner()) {
            Ok(truth) => truth,
            Err(denial) => {
                return Err(WorthQueryPerformedRelationalProductChangeDeliveryDenial::new(
                    Kind::ProductAdmission,
                    format!("selected product truth retention was denied: {denial:?}"),
                    change,
                ));
            }
        };
        let operation = self
            .application()
            .conditional_cleanup
            .routes
            .operations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .admit_clock(handle.binding_identity(), handle.lease());
        let Some(operation) = operation else {
            return Err(
                WorthQueryPerformedRelationalProductChangeDeliveryDenial::new(
                    Kind::ForeignConditionalOperation,
                    "conditional handle does not belong to the selected application runtime",
                    change,
                ),
            );
        };
        let bridge_root = self
            .application()
            .inner
            .runtime
            .bridge_ref()
            .conditional_operations();
        let bridge = bridge_root
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut installed = operation.lock_operation();
        let result = bridge
            .with_view(truth.signal_basis(), |view| {
                installed
                    .select_product_binding(execution, &view, self.application(), &truth)
                    .map_err(|cause| {
                        (
                            Kind::ConditionalProductAdmission,
                            cause.subject().to_owned(),
                        )
                    })?;
                let lowering = installed.selected_lowering().ok_or_else(|| {
                    (
                        Kind::ConditionalProductAdmission,
                        "selected conditional binding has no lowering".to_owned(),
                    )
                })?;
                view.admit_conditional_signal_basis(&lowering, change.signal_basis())
                    .map_err(|cause| (Kind::Bridge(cause.kind()), cause.detail().to_owned()))
            })
            .map_err(|cause| (Kind::Bridge(cause.kind()), cause.detail().to_owned()))
            .and_then(|result| result);
        let binding = match result {
            Ok(binding) => binding,
            Err((kind, detail)) => {
                return Err(
                    WorthQueryPerformedRelationalProductChangeDeliveryDenial::new(
                        kind, detail, change,
                    ),
                )
            }
        };
        // Keep the already-held Bridge read guard across delivery so the strict
        // `bridge -> operation` lock hierarchy is never violated by dropping
        // and reacquiring `bridge.read()` while holding `installed`.
        let outcome = self
            .application()
            .granular_invalidation_installation()
            .retain_product_shared_root()
            .deliver_performed_relational_change_with_bridge(
                phase,
                &bridge,
                &binding,
                dependency_ordinal,
                change,
            )?;
        if let WorthQueryPerformedRelationalProductChangeDeliveryOutcome::Success(receipt) =
            &outcome
        {
            installed.retain_direct_delivery(receipt);
        }
        drop(installed);
        drop(bridge);
        Ok(outcome)
    }
}
