use std::{collections::BTreeMap, sync::Arc};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_runtime_bridge::facade::BridgeConditionalExecutionView;

use worth_runtime_bridge::facade::{
    BridgeInstalledConditionalLowering, BridgeManagedClockBinding, BridgeSealedRuntimeAssembly,
};

use super::{
    ConditionalClockLease, ErasedClockObservationOutcome, WorthQueryConditionalTruthBasis,
};
use crate::domain_computation::primary_graph::conditional_operation::{
    installation::WorthQueryConditionalRuntimeInstallationDenial,
    signal_decision_reentry::WorthQueryRetainedConditionalWake,
    temporal_reconstruction::WorthQueryReconstructedTemporalIntent,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

pub type ConditionalHandoffBridge<'a> =
    crate::domain_computation::primary_graph::managed_bridge::conditional_execution::ConditionalExecutionOwner<'a>;

pub trait WorthQueryInstalledConditionalOperation<Schema>: Send {
    fn release_retired_occurrence(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        occurrence: worth_runtime_world::facade::ProductBranchIncarnation,
        bridge: &ConditionalHandoffBridge<'_>,
    ) -> Result<(), worth_runtime_bridge::facade::BridgeConditionalDenial>;

    fn binding_identity(&self) -> &str;
    fn handoff_to_home(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        bridge: &ConditionalHandoffBridge<'_>,
    ) -> Result<(), crate::domain_computation::primary_graph::WorthQueryHomeRetirementDenial>;

    fn pending_managed_cleanup(
        &self,
    ) -> Option<crate::domain_computation::WorthQueryMutationCleanupFailureKind>;

    fn take_released_managed_cleanup(
        &mut self,
    ) -> Option<crate::domain_computation::primary_graph::WorthQueryApplicationManagedCleanupReceipt>;

    fn installation_canonical_work(
        &self,
    ) -> worth_query_installation::facade::WorthQueryCanonicalWorkEvidence;

    fn clock_lease(&self) -> Arc<ConditionalClockLease>;

    fn admit_operation_binding(
        &self,
        view: &BridgeConditionalExecutionView<'_>,
        basis: &worth_signal::facade::branch::AdmittedSignalBranchBasis,
    ) -> Result<
        (
            worth_runtime_bridge::facade::BridgeConditionalSignalBasisBinding,
            bool,
        ),
        worth_runtime_bridge::facade::BridgeConditionalDenial,
    >;
    fn admit_authored_route(
        &mut self,
        fresh: &worth_runtime_bridge::facade::BridgeFreshAuthoredBindings,
    ) -> Result<(), worth_runtime_bridge::facade::BridgeAuthoredReadmissionDenial>;

    fn selected_clock(
        &self,
        basis: &crate::basis::WorthQueryProductBranchReadIdentity,
    ) -> Option<&BridgeManagedClockBinding>;

    fn selected_lowering(&self) -> Option<Arc<BridgeInstalledConditionalLowering>>;

    fn retain_direct_delivery(
        &mut self,
        _receipt: &worth_runtime_bridge::facade::BridgeCorrespondenceDeliveryReceipt,
    ) {
        unreachable!("conditional operation did not admit direct delivery retention")
    }

    fn select_product_binding(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        bridge: &BridgeConditionalExecutionView<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        truth: &WorthQueryConditionalTruthBasis,
    ) -> Result<(), WorthQueryConditionalRuntimeInstallationDenial>;

    fn reconstruct(
        &mut self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Result<(), WorthQueryConditionalRuntimeInstallationDenial>;

    fn reconcile_reconstruction(
        &mut self,
        bridge: &mut BridgeSealedRuntimeAssembly,
    ) -> Result<(), WorthQueryConditionalRuntimeInstallationDenial>;

    fn prepare_derived_runtime_reinstallation(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        bridge: &mut worth_runtime_bridge::facade::BridgePreparedConditionalReconstitution,
        product: &crate::basis::WorthQueryProductBranchLease,
    ) -> Result<
        WorthQueryPreparedConditionalRuntimeBinding,
        WorthQueryConditionalRuntimeInstallationDenial,
    >;

    fn reconcile_prepared_runtime_reinstallation(
        &self,
        bridge: &mut worth_runtime_bridge::facade::BridgePreparedConditionalReconstitution,
        prepared: &mut WorthQueryPreparedConditionalRuntimeBinding,
    ) -> Result<(), WorthQueryConditionalRuntimeInstallationDenial>;

    fn apply_derived_runtime_reinstallation(
        &mut self,
        prepared: WorthQueryPreparedConditionalRuntimeBinding,
    ) -> Result<(), super::super::installation::WorthQueryConditionalRuntimeInstallationDenial>;

    fn observe_clock(
        &mut self,
        caller_execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        bridge: &BridgeConditionalExecutionView<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        truth: &WorthQueryConditionalTruthBasis,
    ) -> ErasedClockObservationOutcome;

    fn retained_resource_counts(&self) -> WorthQueryConditionalRetainedResourceCounts;

    fn reconstruction_work(
        &self,
    ) -> super::super::temporal_reconstruction::WorthQueryTemporalReconstructionWork;

    fn lifecycle_resources(
        &self,
    ) -> super::super::lifecycle_inventory::WorthQueryConditionalOperationLiveness;

    #[doc(hidden)]
    fn reset_retained_wakes_for_replay_for_test(&mut self) {
        unreachable!("replay reset is only defined for installed temporal operations")
    }

    #[doc(hidden)]
    fn reenter_retained_wakes_continuation_for_test(
        &mut self,
        _phase: &WorthQueryAdvancementPhase<'_>,
        _bridge: &BridgeConditionalExecutionView<'_>,
        _runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        _truth: &WorthQueryConditionalTruthBasis,
    ) -> ErasedClockObservationOutcome {
        unreachable!("continuation replay is only defined for installed temporal operations")
    }

    fn settle_resolved_continuation(
        &mut self,
        _key: [u8; 32],
        _intent: [u8; 32],
        _finish_confirmed: bool,
        _bridge: Option<&BridgeConditionalExecutionView<'_>>,
        _execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) {
    }

    fn temporal_original_key(
        &self,
        _product: &crate::basis::WorthQueryProductBranchLease,
        _intent_identity: &str,
        _revision: u64,
        _host_idempotency: &str,
        _input_identity: &str,
    ) -> Option<
        Result<([u8; 32], [u8; 32]), worth_foundational::facade::CanonicalDigestDerivationDenial>,
    > {
        None
    }
}

#[derive(Clone, Copy, Default)]
pub struct WorthQueryConditionalRetainedResourceCounts {
    pub(in crate::domain_computation::primary_graph::conditional_operation) wakes: usize,
    pub(in crate::domain_computation::primary_graph::conditional_operation) intents: usize,
    pub(in crate::domain_computation::primary_graph::conditional_operation) attempts: usize,
    pub(in crate::domain_computation::primary_graph::conditional_operation) direct_deliveries:
        usize,
}

impl WorthQueryConditionalRetainedResourceCounts {
    pub(super) fn add(&mut self, other: Self) {
        self.wakes += other.wakes;
        self.intents += other.intents;
        self.attempts += other.attempts;
        self.direct_deliveries += other.direct_deliveries;
    }
}

pub struct WorthQueryPreparedConditionalRuntimeBinding {
    pub(super) pending_invalidations:
        worth_runtime_bridge::facade::BridgePendingGranularInvalidations,
    pub(super) lowering: Arc<BridgeInstalledConditionalLowering>,
    pub(super) managed_clock: BridgeManagedClockBinding,
    pub(super) affinity: super::evaluation_affinity::WorthQueryConditionalEvaluationAffinity,
    pub(super) authoritative_commit_cursor:
        Option<worth_relational::facade::publication::PatchStreamPosition>,
    pub(super) commit_watch: worth_runtime_bridge::facade::BridgeRetainedTouchScope,
    pub(in crate::domain_computation::primary_graph::conditional_operation) reconstructed_intent_count:
        usize,
    pub(super) authoritative_reconstruction: Box<dyn std::any::Any + Send>,
}

pub(in crate::domain_computation::primary_graph) struct WorthQueryInstalledTemporalOperation<
    Binding,
    Reconstruction,
    Execution,
    Clock,
    Input,
> {
    pub(in crate::domain_computation::primary_graph::conditional_operation) lifecycle_token:
        Arc<()>,
    pub(in crate::domain_computation::primary_graph::conditional_operation) definition:
        Arc<super::super::definition::WorthQueryTemporalOperationDefinition<Binding, Reconstruction, Execution>>,
    pub(in crate::domain_computation::primary_graph::conditional_operation) bootstrap_route:
        super::super::installation::route_binding::InstalledConditionalRoute,
    pub(in crate::domain_computation::primary_graph::conditional_operation) active_affinity:
        Option<super::evaluation_affinity::WorthQueryConditionalEvaluationAffinity>,
    pub(in crate::domain_computation::primary_graph::conditional_operation) managed_clock:
        Option<BridgeManagedClockBinding>,
    pub(in crate::domain_computation::primary_graph::conditional_operation) runtime_binding_identity:
        Arc<str>,
    pub(in crate::domain_computation::primary_graph::conditional_operation) runtime_canonical_identity:
        Arc<crate::domain_computation::primary_graph::conditional_operation::canonical_identity::WorthQueryTemporalRuntimeBindingIdentity>,
    pub(in crate::domain_computation::primary_graph::conditional_operation) runtime_capability_identity:
        u64,
    pub(in crate::domain_computation::primary_graph::conditional_operation) retained_wakes:
        Vec<WorthQueryRetainedConditionalWake>,
    pub(in crate::domain_computation::primary_graph::conditional_operation) reconstructed_intents:
        BTreeMap<String, WorthQueryReconstructedTemporalIntent<Clock, Input>>,
    pub(in crate::domain_computation::primary_graph::conditional_operation) reconstruction_work:
        crate::domain_computation::primary_graph::conditional_operation::temporal_reconstruction::WorthQueryTemporalReconstructionWork,
    pub(in crate::domain_computation::primary_graph::conditional_operation) authoritative_commit_cursor:
        Option<worth_relational::facade::publication::PatchStreamPosition>,
    pub(in crate::domain_computation::primary_graph::conditional_operation) bootstrap_commit_catch_up_pending:
        bool,
    pub(in crate::domain_computation::primary_graph::conditional_operation) commit_watch:
        worth_runtime_bridge::facade::BridgeRetainedTouchScope,
    pub(in crate::domain_computation::primary_graph::conditional_operation) operation_totals:
        super::operation_totals::WorthQueryTemporalOperationTotals,
    pub(in crate::domain_computation::primary_graph::conditional_operation) pending_invalidations:
        worth_runtime_bridge::facade::BridgePendingGranularInvalidations,
    pub(in crate::domain_computation::primary_graph::conditional_operation) inactive_bindings:
        BTreeMap<
            crate::basis::WorthQueryProductBranchReadPosition,
            super::evaluation_binding::WorthQueryInactiveTemporalEvaluationBinding<Clock, Input>,
        >,
    pub(in crate::domain_computation::primary_graph::conditional_operation) inactive_reclaim_pending:
        bool,
    pub(in crate::domain_computation::primary_graph::conditional_operation) next_evaluation_binding_ordinal:
        u64,
}
