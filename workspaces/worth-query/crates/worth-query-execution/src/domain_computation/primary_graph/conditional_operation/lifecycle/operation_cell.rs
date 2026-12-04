use std::sync::{Arc, Mutex, MutexGuard};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

use worth_runtime_bridge::facade::BridgeConditionalExecutionView;

use super::{
    ConditionalClockLease, ErasedClockObservationOutcome, WorthQueryConditionalTruthBasis,
    WorthQueryInstalledConditionalOperation,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

/// Retained ownership of one installed operation. The lease is immutable and
/// lookup never needs to acquire the operation's execution mutex.
pub struct WorthQueryConditionalOperationCell<Schema> {
    operation: Arc<Mutex<Box<dyn WorthQueryInstalledConditionalOperation<Schema>>>>,
    lease: Arc<ConditionalClockLease>,
}

impl<Schema> Clone for WorthQueryConditionalOperationCell<Schema> {
    fn clone(&self) -> Self {
        Self {
            operation: Arc::clone(&self.operation),
            lease: Arc::clone(&self.lease),
        }
    }
}

impl<Schema> WorthQueryConditionalOperationCell<Schema> {
    pub(super) fn new(operation: Box<dyn WorthQueryInstalledConditionalOperation<Schema>>) -> Self {
        Self {
            lease: operation.clock_lease(),
            operation: Arc::new(Mutex::new(operation)),
        }
    }

    pub(super) fn matches_clock_lease(&self, lease: &Arc<ConditionalClockLease>) -> bool {
        Arc::ptr_eq(&self.lease, lease)
    }

    pub(in crate::domain_computation::primary_graph) fn admit_operation_binding(
        &self,
        view: &BridgeConditionalExecutionView<'_>,
        basis: &worth_signal::facade::branch::AdmittedSignalBranchBasis,
    ) -> Result<
        (
            worth_runtime_bridge::facade::BridgeConditionalSignalBasisBinding,
            bool,
        ),
        worth_runtime_bridge::facade::BridgeConditionalDenial,
    > {
        self.lock_operation().admit_operation_binding(view, basis)
    }

    pub(in crate::domain_computation::primary_graph) fn lock_operation(
        &self,
    ) -> MutexGuard<'_, Box<dyn WorthQueryInstalledConditionalOperation<Schema>>> {
        self.operation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(in crate::domain_computation::primary_graph::conditional_operation) fn observe_clock(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        bridge: &BridgeConditionalExecutionView<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        truth: &WorthQueryConditionalTruthBasis,
    ) -> ErasedClockObservationOutcome {
        if let Err(denial) = execution.consult() {
            return ErasedClockObservationOutcome::Failed {
                kind: super::WorthQueryConditionalClockObservationFailureKind::ExecutionRequest(
                    crate::domain_computation::primary_graph::application_contribution::advancement_denial(denial),
                ),
                detail: String::new(),
            };
        }
        let mut operation = self.lock_operation();
        if let Err(denial) = operation.select_product_binding(execution, bridge, runtime, truth) {
            return ErasedClockObservationOutcome::Failed {
                kind: installation_denial_observation_kind(denial.kind()),
                detail: denial.subject().to_string(),
            };
        }
        operation.observe_clock(execution, phase, bridge, runtime, truth)
    }

    pub(in crate::domain_computation::primary_graph::conditional_operation) fn reenter_retained_wakes_continuation_for_test(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        bridge: &BridgeConditionalExecutionView<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        truth: &WorthQueryConditionalTruthBasis,
    ) -> ErasedClockObservationOutcome {
        self.lock_operation()
            .reenter_retained_wakes_continuation_for_test(phase, bridge, runtime, truth)
    }

    pub(in crate::domain_computation::primary_graph::conditional_operation) fn admit_product_binding(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        bridge: &BridgeConditionalExecutionView<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        truth: &WorthQueryConditionalTruthBasis,
    ) -> Result<(), super::super::installation::WorthQueryConditionalRuntimeInstallationDenial>
    {
        self.lock_operation()
            .select_product_binding(execution, bridge, runtime, truth)
    }
}

fn installation_denial_observation_kind(
    kind: super::super::installation::WorthQueryConditionalRuntimeInstallationDenialKind,
) -> super::WorthQueryConditionalClockObservationFailureKind {
    match kind {
        super::super::installation::WorthQueryConditionalRuntimeInstallationDenialKind::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        } => super::WorthQueryConditionalClockObservationFailureKind::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        },
        _ => super::WorthQueryConditionalClockObservationFailureKind::RuntimeRejected,
    }
}

mod court_doors_for_test;
