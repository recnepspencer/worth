use super::super::super::completion::CompletionLane;
use crate::domain_computation::managed_run::execution_lane::Direct;
use crate::domain_computation::WorthQueryRunningDirectRun;
use crate::domain_computation::{
    WorthQueryBoundGraphExecutionReceipt, WorthQueryConvergenceDomainEvidenceBinding,
    WorthQueryConvergenceDomainEvidenceBindingDenial, WorthQueryManagedRunTerminalKind,
};

impl CompletionLane for Direct {
    fn receipt(completed: &Self::Completion) -> &WorthQueryBoundGraphExecutionReceipt {
        completed.receipt()
    }

    fn bind_evidence(
        completed: &Self::Completion,
        _stage: &Self::EvidenceStage,
        candidate: &str,
    ) -> Result<
        WorthQueryConvergenceDomainEvidenceBinding,
        WorthQueryConvergenceDomainEvidenceBindingDenial,
    > {
        completed.bind_convergence_candidate_evidence(candidate)
    }

    fn into_running(completed: Self::Completion) -> WorthQueryRunningDirectRun {
        completed.into_running()
    }

    fn terminal_kind(terminal: &Self::Terminal) -> WorthQueryManagedRunTerminalKind {
        terminal.kind()
    }

    fn completed_work_units(terminal: &Self::Terminal) -> u64 {
        terminal.provider_work().completed_work_units()
    }
}
