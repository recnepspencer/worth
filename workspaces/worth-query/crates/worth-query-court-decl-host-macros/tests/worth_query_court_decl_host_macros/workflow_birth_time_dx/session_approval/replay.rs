//! Recorded approval resolves under a caller budget that cannot fund execution.
use super::*;

pub(super) fn zero_work() -> ExecutionBudget {
    let default = DEFAULT_HOST_EXECUTION_POLICY;
    ExecutionBudget::new(
        default.max_workers(),
        default.charged_memory_bytes(),
        Some(0),
    )
}

pub(super) fn assert_unfunded_replay(
    session: &Session<'_, BirthProgram>,
    required: &RequiredWorkflowOperation,
    subject: &RequestSubject,
    committed: &worth_query_host::facade::primary_graph::WorthQueryApplicationCommitReceipt,
) {
    let replay = session
        .workflows()
        .execute_capability_operation::<RequestWorkflow, _>(required, subject.clone(), &6);
    match replay {
        Err(WorthQuerySessionWorkflowOperationDenial::Run(
            WorthQuerySessionRunDenial::AlreadyCommitted(receipt),
        )) => assert_eq!(receipt.commit_reference(), committed.commit_reference()),
        Err(WorthQuerySessionWorkflowOperationDenial::Run(
            WorthQuerySessionRunDenial::RecoveredCommitted(receipt),
        )) => assert_eq!(receipt.commit_reference(), committed.commit_reference()),
        other => panic!("the zero-work retry must resolve the recorded approval: {other:?}"),
    }
}
