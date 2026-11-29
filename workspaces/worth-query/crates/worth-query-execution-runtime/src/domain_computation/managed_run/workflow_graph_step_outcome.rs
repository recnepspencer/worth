use super::super::WorthQueryRunningWorkflowRun;
use super::{WorthQueryActiveWorkflowGraphExecution, WorthQueryPausedWorkflowGraphExecution};
use crate::domain_computation::domain_evidence_binding::WorthQueryBoundExecutionSnapshotIdentity;
use crate::domain_computation::WorthQueryBoundGraphExecutionReceipt;

pub struct WorthQueryCompletedWorkflowGraphExecution {
    running: WorthQueryRunningWorkflowRun,
    receipt: WorthQueryBoundGraphExecutionReceipt,
}

pub struct WorthQueryCompletedWorkflowEvidenceOwner<'a> {
    authority: &'a crate::domain_computation::WorthQueryExecutionBoundOperationAuthority,
    session: &'a crate::domain_computation::WorthQueryExecutionProviderSession,
    logical_run_identity: &'a str,
    stage_identity: &'a str,
    execution_snapshot: WorthQueryBoundExecutionSnapshotIdentity,
    receipt: &'a WorthQueryBoundGraphExecutionReceipt,
}

impl WorthQueryCompletedWorkflowGraphExecution {
    pub(super) fn new(
        running: WorthQueryRunningWorkflowRun,
        receipt: WorthQueryBoundGraphExecutionReceipt,
        _owner: super::WorthQueryWorkflowGraphCompletionPermit,
    ) -> Self {
        Self { running, receipt }
    }

    pub fn run_identity(&self) -> &str {
        self.running.identity()
    }

    pub fn receipt(&self) -> &WorthQueryBoundGraphExecutionReceipt {
        &self.receipt
    }

    pub fn into_running(self) -> WorthQueryRunningWorkflowRun {
        self.running
    }

    pub fn bind_convergence_candidate_evidence(
        &self,
        stage_identity: &str,
        candidate_selection_key: &str,
    ) -> Result<
        crate::domain_computation::WorthQueryConvergenceDomainEvidenceBinding,
        crate::domain_computation::WorthQueryConvergenceDomainEvidenceBindingDenial,
    > {
        let owner = WorthQueryCompletedWorkflowEvidenceOwner {
            authority: self.running.completed_evidence_authority(),
            session: self.running.completed_evidence_session(),
            logical_run_identity: self.running.logical_run_identity(),
            stage_identity,
            execution_snapshot: WorthQueryBoundExecutionSnapshotIdentity::capture(
                self.running.execution_snapshot_reference().into(),
            ),
            receipt: &self.receipt,
        };
        self.receipt
            .derive_workflow_convergence_evidence(owner, candidate_selection_key)
    }
}

impl WorthQueryCompletedWorkflowEvidenceOwner<'_> {
    pub fn authority(
        &self,
    ) -> &crate::domain_computation::WorthQueryExecutionBoundOperationAuthority {
        self.authority
    }

    pub fn session(&self) -> &crate::domain_computation::WorthQueryExecutionProviderSession {
        self.session
    }

    pub fn logical_run_identity(&self) -> &str {
        self.logical_run_identity
    }

    pub fn stage_identity(&self) -> &str {
        self.stage_identity
    }

    pub fn execution_snapshot(&self) -> &WorthQueryBoundExecutionSnapshotIdentity {
        &self.execution_snapshot
    }

    pub fn receipt(&self) -> &WorthQueryBoundGraphExecutionReceipt {
        self.receipt
    }
}

#[path = "workflow_graph_step_outcome_court_doors_for_test.rs"]
mod court_doors_for_test;
