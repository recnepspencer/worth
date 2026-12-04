//! Admissions and running custody, parameterized by the resources each lane owns.

use super::execution_lane::ExecutionLane;
use super::provider_work::WorthQueryManagedProviderWorkLedger;
use super::{
    WorthQueryManagedRelationalObservation, WorthQueryManagedRunCounters,
    WorthQueryManagedRunDenial, WorthQueryManagedRunDenialKind, WorthQueryManagedRunTerminalKind,
    WorthQueryManagedSafePointFailure, WorthQueryManagedSafePointObservation,
};
use crate::domain_computation::primary_graph::WorthQueryForeignAdvancementPhase;
use crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase;
use crate::domain_computation::{
    WorthQueryExecutionBoundOperationAuthority, WorthQueryExecutionResourceAttemptEvidence,
};
use worth_runtime_bridge::facade::{BridgeBoundExecutionBasis, BridgeManagedQueueOccupancy};

pub trait ManagedRunLane: ExecutionLane + Sized {
    type Affinity;
    type Artifacts;
    type ArtifactOccurrences;

    const UNCERTAIN_COMPLETION: &'static str;
    const REJECTION_NAME: &'static str;
    const INVALID_SNAPSHOT_IDENTITY: &'static str;

    fn identity(affinity: &Self::Affinity) -> &str;
    fn logical_identity(affinity: &Self::Affinity) -> &str;
    fn belongs_to_operation(
        affinity: &Self::Affinity,
        operation: &WorthQueryExecutionBoundOperationAuthority,
    ) -> bool;
    fn evidence(affinity: &Self::Affinity) -> &WorthQueryExecutionResourceAttemptEvidence;
    fn provider_session_description(affinity: &Self::Affinity) -> &str;
    fn retained_capacity_reservation_count(affinity: &Self::Affinity) -> usize;
    fn provider_work_has_uncertainty(affinity: &Self::Affinity) -> bool;
    fn ledger(affinity: &mut Self::Affinity) -> &mut WorthQueryManagedProviderWorkLedger;
    fn observe_safe_point(
        affinity: &Self::Affinity,
        bridge: &BridgeBoundExecutionBasis,
    ) -> Result<WorthQueryManagedSafePointObservation, WorthQueryManagedSafePointFailure>;
    fn terminal(
        running: RunningRun<Self>,
        kind: WorthQueryManagedRunTerminalKind,
    ) -> Self::Terminal;
}

pub struct AdmittedRun<Lane: ManagedRunLane> {
    pub(super) affinity: Lane::Affinity,
    pub(super) bridge_basis: BridgeBoundExecutionBasis,
    pub(super) relational_basis: WorthQueryManagedRelationalObservation,
    pub(super) counters: WorthQueryManagedRunCounters,
}

impl<Lane: ManagedRunLane> AdmittedRun<Lane> {
    pub fn identity(&self) -> &str {
        Lane::identity(&self.affinity)
    }

    pub fn logical_run_identity(&self) -> &str {
        Lane::logical_identity(&self.affinity)
    }

    pub fn counters(&self) -> &WorthQueryManagedRunCounters {
        &self.counters
    }

    pub(crate) fn belongs_to_operation(
        &self,
        operation: &WorthQueryExecutionBoundOperationAuthority,
    ) -> bool {
        Lane::belongs_to_operation(&self.affinity, operation)
    }

    pub(super) fn into_running(
        self,
        artifacts: Lane::Artifacts,
        provider_artifact_occurrences: Lane::ArtifactOccurrences,
    ) -> RunningRun<Lane> {
        RunningRun {
            affinity: self.affinity,
            bridge_basis: self.bridge_basis,
            relational_basis: self.relational_basis,
            counters: self.counters,
            artifacts,
            provider_artifact_occurrences,
        }
    }
}

pub struct RunningRun<Lane: ManagedRunLane> {
    pub(super) affinity: Lane::Affinity,
    pub(super) bridge_basis: BridgeBoundExecutionBasis,
    pub(super) relational_basis: WorthQueryManagedRelationalObservation,
    pub(super) counters: WorthQueryManagedRunCounters,
    pub(super) artifacts: Lane::Artifacts,
    pub(super) provider_artifact_occurrences: Lane::ArtifactOccurrences,
}

impl<Lane: ManagedRunLane> RunningRun<Lane> {
    pub fn identity(&self) -> &str {
        Lane::identity(&self.affinity)
    }

    pub fn logical_run_identity(&self) -> &str {
        Lane::logical_identity(&self.affinity)
    }

    pub fn provider_session_identity(&self) -> &str {
        Lane::provider_session_description(&self.affinity)
    }

    pub fn evidence(&self) -> &WorthQueryExecutionResourceAttemptEvidence {
        Lane::evidence(&self.affinity)
    }

    /// Borrows the request only after checking this run's installed owner.
    pub fn request_in_advancement<'a>(
        &self,
        phase: &'a WorthQueryAdvancementPhase<'_>,
    ) -> Result<worth_execution::ExecutionRequest<'a, 'a>, WorthQueryForeignAdvancementPhase> {
        phase.request_for_managed(&self.relational_basis)
    }

    pub(crate) fn execution_owner_identity(
        &self,
    ) -> Option<worth_runtime_world::facade::RuntimeWorldOwnerIdentity> {
        self.relational_basis.owner_identity()
    }

    pub(crate) fn execution_source_instance_id(&self) -> u64 {
        self.relational_basis.identity().runtime_instance_id()
    }

    pub(crate) fn execution_snapshot_reference(&self) -> String {
        let parts = self
            .bridge_basis
            .observation()
            .snapshot_identity()
            .relational_snapshot_parts()
            .expect(Lane::INVALID_SNAPSHOT_IDENTITY);
        format!(
            "worth-query-managed-snapshot|runtime={}|snapshot={}|version={}",
            self.execution_source_instance_id(),
            parts.snapshot_id(),
            parts.version_id(),
        )
    }

    pub fn observe_safe_point(
        &self,
    ) -> Result<WorthQueryManagedSafePointObservation, WorthQueryManagedSafePointFailure> {
        Lane::observe_safe_point(&self.affinity, &self.bridge_basis)
    }

    pub(super) fn retained_capacity_reservation_count(&self) -> usize {
        Lane::retained_capacity_reservation_count(&self.affinity)
    }

    pub(super) fn provider_work_mut(&mut self) -> &mut WorthQueryManagedProviderWorkLedger {
        Lane::ledger(&mut self.affinity)
    }

    pub(super) fn bridge_basis(&self) -> &BridgeBoundExecutionBasis {
        &self.bridge_basis
    }

    pub(super) fn bridge_basis_mut(&mut self) -> &mut BridgeBoundExecutionBasis {
        &mut self.bridge_basis
    }

    pub(super) fn release_or_retain_queue_occupancy(
        &mut self,
        occupancy: BridgeManagedQueueOccupancy,
    ) -> bool {
        Lane::ledger(&mut self.affinity)
            .release_or_retain_queue_occupancy(&mut self.bridge_basis, occupancy)
    }

    pub fn abandon(self) -> Lane::Terminal {
        self.terminal(WorthQueryManagedRunTerminalKind::Failed)
    }

    pub fn completed(self) -> Result<Lane::Terminal, RunCompletionRejection<Lane>> {
        if Lane::provider_work_has_uncertainty(&self.affinity) {
            return Err(RunCompletionRejection {
                denial: WorthQueryManagedRunDenial::new(
                    WorthQueryManagedRunDenialKind::UnverifiedProviderWork,
                    Lane::UNCERTAIN_COMPLETION,
                    self.counters.clone(),
                ),
                running: self,
            });
        }
        Ok(self.terminal(WorthQueryManagedRunTerminalKind::Completed))
    }

    pub fn terminal(self, kind: WorthQueryManagedRunTerminalKind) -> Lane::Terminal {
        Lane::terminal(self, kind)
    }

    pub(crate) fn terminate_for_convergence(
        self,
        kind: WorthQueryManagedRunTerminalKind,
    ) -> Lane::Terminal {
        self.terminal(kind)
    }
}

pub struct RunCompletionRejection<Lane: ManagedRunLane> {
    denial: WorthQueryManagedRunDenial,
    running: RunningRun<Lane>,
}

impl<Lane: ManagedRunLane> RunCompletionRejection<Lane> {
    pub fn denial(&self) -> &WorthQueryManagedRunDenial {
        &self.denial
    }

    pub fn into_running(self) -> RunningRun<Lane> {
        self.running
    }
}

impl<Lane: ManagedRunLane> std::fmt::Debug for RunCompletionRejection<Lane> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct(Lane::REJECTION_NAME)
            .field("denial", &self.denial)
            .field("run_identity", &self.running.identity())
            .finish()
    }
}

macro_rules! run_affinity_operations {
    () => {
        fn identity(affinity: &Self::Affinity) -> &str {
            affinity.attempt_identity()
        }
        fn logical_identity(affinity: &Self::Affinity) -> &str {
            affinity.logical_identity()
        }
        fn belongs_to_operation(
            affinity: &Self::Affinity,
            operation: &WorthQueryExecutionBoundOperationAuthority,
        ) -> bool {
            affinity.belongs_to_operation(operation)
        }
        fn evidence(affinity: &Self::Affinity) -> &WorthQueryExecutionResourceAttemptEvidence {
            affinity.evidence()
        }
        fn provider_session_description(affinity: &Self::Affinity) -> &str {
            affinity.provider_session_description()
        }
        fn retained_capacity_reservation_count(affinity: &Self::Affinity) -> usize {
            affinity.retained_capacity_reservation_count()
        }
        fn provider_work_has_uncertainty(affinity: &Self::Affinity) -> bool {
            affinity.provider_work_has_uncertainty()
        }
        fn ledger(
            affinity: &mut Self::Affinity,
        ) -> &mut super::provider_work::WorthQueryManagedProviderWorkLedger {
            affinity.provider_work_mut()
        }
    };
}

pub(super) use run_affinity_operations;

impl<Lane: ManagedRunLane + 'static> std::fmt::Display for RunCompletionRejection<Lane> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Run completion denied.")
    }
}

impl<Lane: ManagedRunLane + 'static> std::error::Error for RunCompletionRejection<Lane> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.denial)
    }
}
