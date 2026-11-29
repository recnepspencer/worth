use super::super::super::completion::CompletionLane;
use crate::domain_computation::managed_run::execution_lane::Workflow;
use crate::domain_computation::WorthQueryRunningWorkflowRun;
use crate::domain_computation::{
    WorthQueryBoundGraphExecutionReceipt, WorthQueryConvergenceDomainEvidenceBinding,
    WorthQueryConvergenceDomainEvidenceBindingDenial, WorthQueryManagedRunTerminalKind,
};

impl CompletionLane for Workflow {
    fn receipt(completed: &Self::Completion) -> &WorthQueryBoundGraphExecutionReceipt {
        completed.receipt()
    }

    fn bind_evidence(
        completed: &Self::Completion,
        stage: &Self::EvidenceStage,
        candidate: &str,
    ) -> Result<
        WorthQueryConvergenceDomainEvidenceBinding,
        WorthQueryConvergenceDomainEvidenceBindingDenial,
    > {
        completed.bind_convergence_candidate_evidence(stage, candidate)
    }

    fn into_running(completed: Self::Completion) -> WorthQueryRunningWorkflowRun {
        completed.into_running()
    }

    fn terminal_kind(terminal: &Self::Terminal) -> WorthQueryManagedRunTerminalKind {
        terminal.kind()
    }

    fn completed_work_units(terminal: &Self::Terminal) -> u64 {
        terminal.provider_work().completed_work_units()
    }
}
