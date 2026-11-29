use std::sync::Arc;

use super::WorthQueryManagedRelationalObservation;
use worth_runtime_bridge::facade::BridgeBoundExecutionBasis;

use super::{
    WorthQueryManagedGraphCallRequest, WorthQueryManagedRunCounters,
    WorthQueryManagedRunTerminalKind, WorthQueryManagedSafePointFailure,
    WorthQueryManagedSafePointObservation, WorthQueryManagedWorkflowArtifactAuthority,
};
use crate::domain_computation::artifact_owner::{
    WorthQueryArtifactOccurrenceLedger, WorthQueryWorkflowArtifactAuthority,
    WorthQueryWorkflowArtifactRegistryEvidence,
};
use crate::domain_computation::{
    WorthQueryArtifactDenial, WorthQueryArtifactDenialKind,
    WorthQueryExecutionBoundOperationAuthority, WorthQueryExecutionResourceAttemptEvidence,
    WorthQueryGraphProviderCallRequest, WorthQueryWorkflowExecutionResourceAttempt,
};

mod provider_plan_admission;
mod run_affinity;
mod running_observations;
pub(super) use running_observations::StageGraphCallDenial;
mod running_operations;
mod terminal;
#[path = "workflow_yield_freeze.rs"]
pub mod yield_freeze;

pub use provider_plan_admission::WorthQueryWorkflowProviderPlanPermit;
pub(super) use run_affinity::{
    WorthQueryWorkflowAffinityCleanupReceipt, WorthQueryWorkflowRunProviderRestoreOutcome,
    WorthQueryWorkflowRunReadmissionPending, WorthQueryWorkflowRunRestoredPending,
    WorthQueryWorkflowYieldReleasePending,
};
pub use run_affinity::{WorthQueryWorkflowRunAffinity, WorthQueryWorkflowRunTransitionPermit};
pub use terminal::{
    WorthQueryWorkflowRunCleanupFailure, WorthQueryWorkflowRunCleanupInspection,
    WorthQueryWorkflowRunCleanupOutcome, WorthQueryWorkflowRunCleanupPending,
    WorthQueryWorkflowRunCleanupReceipt, WorthQueryWorkflowRunTerminal,
};

use super::execution_lane::Workflow;
use super::run::{
    run_affinity_operations, AdmittedRun, ManagedRunLane, RunCompletionRejection, RunningRun,
};

pub type WorthQueryAdmittedWorkflowRun = AdmittedRun<Workflow>;
pub type WorthQueryRunningWorkflowRun = RunningRun<Workflow>;
pub type WorthQueryWorkflowRunCompletionRejection = RunCompletionRejection<Workflow>;

impl WorthQueryAdmittedWorkflowRun {
    pub(crate) fn new(
        _operation: &WorthQueryExecutionBoundOperationAuthority,
        resource_attempt: WorthQueryWorkflowExecutionResourceAttempt,
        bridge_basis: BridgeBoundExecutionBasis,
        relational_basis: WorthQueryManagedRelationalObservation,
        counters: WorthQueryManagedRunCounters,
    ) -> Self {
        Self {
            affinity: WorthQueryWorkflowRunAffinity::initial(resource_attempt),
            bridge_basis,
            relational_basis,
            counters,
        }
    }

    pub fn start(
        self,
    ) -> Result<WorthQueryRunningWorkflowRun, WorthQueryWorkflowRunStartRejection> {
        let artifacts = match self.affinity.bind_managed_workflow_artifacts() {
            Ok(artifacts) => artifacts,
            Err(denial) => {
                return Err(WorthQueryWorkflowRunStartRejection {
                    denial,
                    admitted: self,
                    artifacts: None,
                });
            }
        };
        self.finish_start(artifacts)
    }

    #[doc(hidden)]
    pub fn start_with_artifacts(
        self,
        artifacts: WorthQueryWorkflowArtifactAuthority,
    ) -> Result<WorthQueryRunningWorkflowRun, WorthQueryWorkflowRunStartRejection> {
        if !artifacts.belongs_to_binding(self.affinity.binding_authority()) {
            return Err(WorthQueryWorkflowRunStartRejection {
                denial: WorthQueryArtifactDenial::new(
                    WorthQueryArtifactDenialKind::RunMismatch,
                    None,
                    "managed workflow artifacts belong to a different operation binding",
                ),
                admitted: self,
                artifacts: Some(artifacts),
            });
        }
        self.finish_start(artifacts)
    }

    fn finish_start(
        self,
        artifacts: WorthQueryWorkflowArtifactAuthority,
    ) -> Result<WorthQueryRunningWorkflowRun, WorthQueryWorkflowRunStartRejection> {
        let provider_artifact_occurrences = Arc::new(WorthQueryArtifactOccurrenceLedger::default());
        Ok(self.into_running(artifacts, provider_artifact_occurrences))
    }

    pub fn release(
        self,
    ) -> crate::domain_computation::WorthQueryWorkflowExecutionAttemptReleaseReceipt {
        self.affinity.release_initial()
    }
}

pub struct WorthQueryWorkflowRunStartRejection {
    denial: WorthQueryArtifactDenial,
    admitted: WorthQueryAdmittedWorkflowRun,
    artifacts: Option<WorthQueryWorkflowArtifactAuthority>,
}

impl WorthQueryWorkflowRunStartRejection {
    pub fn denial(&self) -> &WorthQueryArtifactDenial {
        &self.denial
    }

    pub fn into_admitted(self) -> WorthQueryAdmittedWorkflowRun {
        if let Some(artifacts) = self.artifacts {
            artifacts.registry().close_cancelled();
        }
        self.admitted
    }

    pub fn release(
        self,
    ) -> crate::domain_computation::WorthQueryWorkflowExecutionAttemptReleaseReceipt {
        if let Some(artifacts) = self.artifacts {
            artifacts.registry().close_cancelled();
        }
        self.admitted.release()
    }
}

impl std::fmt::Debug for WorthQueryWorkflowRunStartRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryWorkflowRunStartRejection")
            .field("denial", &self.denial)
            .field("run_identity", &self.admitted.identity())
            .finish()
    }
}

impl WorthQueryRunningWorkflowRun {
    pub(super) fn relational_basis(&self) -> &WorthQueryManagedRelationalObservation {
        &self.relational_basis
    }

    pub(crate) fn owner_restore_readmission(
        affinity: WorthQueryWorkflowRunAffinity,
        bridge_basis: BridgeBoundExecutionBasis,
        relational_basis: WorthQueryManagedRelationalObservation,
        counters: WorthQueryManagedRunCounters,
        artifacts: WorthQueryWorkflowArtifactAuthority,
        provider_artifact_occurrences: Arc<WorthQueryArtifactOccurrenceLedger>,
        _owner: &WorthQueryWorkflowRunTransitionPermit,
    ) -> Self {
        Self {
            affinity,
            bridge_basis,
            relational_basis,
            counters,
            artifacts,
            provider_artifact_occurrences,
        }
    }
}

mod court_doors_for_test;

impl ManagedRunLane for Workflow {
    type Affinity = WorthQueryWorkflowRunAffinity;
    type Artifacts = WorthQueryWorkflowArtifactAuthority;
    type ArtifactOccurrences = Arc<WorthQueryArtifactOccurrenceLedger>;

    const UNCERTAIN_COMPLETION: &'static str =
        "workflow provider work must be receipt-bound before completion";
    const REJECTION_NAME: &'static str = "WorthQueryWorkflowRunCompletionRejection";
    const INVALID_SNAPSHOT_IDENTITY: &'static str =
        "managed Relational workflow validates typed snapshot identity";

    run_affinity_operations!();

    fn observe_safe_point(
        affinity: &Self::Affinity,
        bridge: &BridgeBoundExecutionBasis,
    ) -> Result<WorthQueryManagedSafePointObservation, WorthQueryManagedSafePointFailure> {
        super::safe_point_observation::observe_managed_run_safe_point(
            affinity.attempt_description_arc(),
            bridge,
        )
    }

    fn terminal(
        running: RunningRun<Self>,
        kind: WorthQueryManagedRunTerminalKind,
    ) -> Self::Terminal {
        WorthQueryWorkflowRunTerminal::from_running(running, kind)
    }
}

impl std::fmt::Display for WorthQueryWorkflowRunStartRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Workflow run start denied.")
    }
}

impl std::error::Error for WorthQueryWorkflowRunStartRejection {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.denial)
    }
}
