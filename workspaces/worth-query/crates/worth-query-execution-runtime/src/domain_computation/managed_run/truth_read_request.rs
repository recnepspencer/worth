use worth_relational::facade::branch::RelationalBranchBasisDescriptor;
use worth_runtime_bridge::facade::{
    BridgeDeliveryIntent, BridgeDiagnosticsTier, BridgeReplayMode,
    BridgeTruthViewEvaluationRequest, SnapshotReadPacket, TruthBranchIdentity,
};

pub struct WorthQueryManagedTruthReadRequest {
    relational_basis: RelationalBranchBasisDescriptor,
    evaluation: BridgeTruthViewEvaluationRequest,
    diagnostics_override: Option<BridgeDiagnosticsTier>,
    product_observation: Option<worth_runtime_world::facade::ProductBranchObservation>,
}

impl WorthQueryManagedTruthReadRequest {
    pub(crate) fn from_relational_basis(
        relational_basis: RelationalBranchBasisDescriptor,
        packet: SnapshotReadPacket,
    ) -> Self {
        let evaluation = BridgeTruthViewEvaluationRequest::for_branch_head(
            TruthBranchIdentity::relational(relational_basis.branch_id().clone()),
        )
        .with_read_packet(packet)
        .with_replay_mode(BridgeReplayMode::Disabled);
        Self {
            relational_basis,
            evaluation,
            diagnostics_override: None,
            product_observation: None,
        }
    }

    pub(crate) fn from_product_observation(
        observation: worth_runtime_world::facade::ProductBranchObservation,
        packet: SnapshotReadPacket,
    ) -> Self {
        let basis = observation.basis().relational_basis().descriptor().clone();
        let mut request = Self::from_relational_basis(basis, packet);
        request.product_observation = Some(observation);
        request
    }

    pub fn with_replay_mode(mut self, replay_mode: BridgeReplayMode) -> Self {
        self.evaluation = self.evaluation.with_replay_mode(replay_mode);
        self
    }

    pub fn with_diagnostics_tier(mut self, diagnostics_tier: BridgeDiagnosticsTier) -> Self {
        self.diagnostics_override = Some(diagnostics_tier);
        self
    }

    pub fn with_delivery_intent(mut self, delivery_intent: BridgeDeliveryIntent) -> Self {
        self.evaluation = self.evaluation.with_delivery_intent(delivery_intent);
        self
    }

    pub(crate) fn into_parts(
        self,
        baseline: BridgeDiagnosticsTier,
    ) -> (
        RelationalBranchBasisDescriptor,
        BridgeTruthViewEvaluationRequest,
        Option<worth_runtime_world::facade::ProductBranchObservation>,
    ) {
        (
            self.relational_basis,
            self.evaluation
                .with_diagnostics_tier(self.diagnostics_override.unwrap_or(baseline)),
            self.product_observation,
        )
    }

    pub(crate) fn matches_operation_product(
        &self,
        operation: &crate::domain_computation::WorthQueryExecutionBoundOperationAuthority,
    ) -> bool {
        match (
            operation.application_product_observation(),
            self.product_observation.as_ref(),
        ) {
            (Some(expected), Some(selected)) => expected == selected,
            (None, None) => true,
            _ => false,
        }
    }
}

/// Crate-boundary internal port for `WorthQueryManagedTruthReadRequest`.
/// Never exported on `worth-query-execution::facade` or Host.
pub trait ManagedTruthReadRequestInternalPort: Sized {
    fn from_relational_basis(
        relational_basis: RelationalBranchBasisDescriptor,
        packet: SnapshotReadPacket,
    ) -> Self;
}

impl ManagedTruthReadRequestInternalPort for WorthQueryManagedTruthReadRequest {
    fn from_relational_basis(
        relational_basis: RelationalBranchBasisDescriptor,
        packet: SnapshotReadPacket,
    ) -> Self {
        Self::from_relational_basis(relational_basis, packet)
    }
}

mod court_doors_for_test;
