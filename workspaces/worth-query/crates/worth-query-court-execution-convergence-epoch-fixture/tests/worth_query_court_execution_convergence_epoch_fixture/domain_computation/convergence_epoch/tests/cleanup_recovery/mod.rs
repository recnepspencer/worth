use crate::domain_computation::convergence_epoch::tests::terminal_fixture::converged_terminal;
use crate::domain_computation::convergence_epoch::tests::terminal_fixture::workflow_converged_terminal;
use worth_query_execution::facade::convergence_epoch::WorthQueryConvergenceTerminalKind;
use worth_query_execution::facade::convergence_epoch::WorthQueryWorkflowConvergenceCleanupOutcome;

#[test]
#[expect(clippy::disallowed_methods, reason = "Foreign-thread court")]
fn direct_cleanup_recovery_preserves_epoch_evidence_and_counts_the_retry() {
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|active_phase| {
        let bootstrap = active_phase.bootstrap_for_test();
        let resource_request = bootstrap.execution_request();

        let phase = &active_phase;
        let execution = phase;

        let terminal = converged_terminal(execution, resource_request);
        let identity = terminal.identity().to_owned();
        let failure = std::thread::spawn(move || match terminal.cleanup() {
            Ok(_) => panic!("foreign thread finalized the convergence Signal basis"),
            Err(failure) => failure,
        })
        .join()
        .expect("foreign-thread cleanup must return its recovery authority");

        assert_eq!(failure.identity(), identity);
        assert_eq!(failure.kind(), WorthQueryConvergenceTerminalKind::Converged);
        assert_eq!(failure.counters().cleanup_attempt_count(), 1);
        assert_eq!(failure.counters().cleanup_completion_count(), 0);
        assert_eq!(failure.incumbents().len(), 1);
        assert!(failure.latest_report().is_some());
        assert!(failure.indeterminate_cause().is_none());
        let receipt = match failure.retry() {
            Ok(receipt) => receipt,
            Err(_) => panic!("owner thread did not finalize the same convergence terminal"),
        };
        assert_eq!(receipt.identity(), identity);
        assert_eq!(receipt.kind(), WorthQueryConvergenceTerminalKind::Converged);
        assert_eq!(receipt.counters().cleanup_attempt_count(), 2);
        assert_eq!(receipt.counters().cleanup_completion_count(), 1);
        assert_eq!(receipt.incumbents().len(), 1);
        assert!(receipt.latest_report().is_some());
    });
}

#[test]
#[expect(clippy::disallowed_methods, reason = "Foreign-thread court")]
fn workflow_cleanup_recovery_preserves_epoch_evidence_and_counts_the_retry() {
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|active_phase| {
        let bootstrap = active_phase.bootstrap_for_test();
        let resource_request = bootstrap.execution_request();

        let phase = &active_phase;
        let execution = phase;

        let terminal = workflow_converged_terminal(execution, resource_request);
        let identity = terminal.identity().to_owned();
        let failure = std::thread::spawn(move || match terminal.cleanup() {
            WorthQueryWorkflowConvergenceCleanupOutcome::RecoveryRequired(failure) => failure,
            WorthQueryWorkflowConvergenceCleanupOutcome::Complete(_) => {
                panic!("foreign thread finalized the workflow convergence Signal basis")
            }
            WorthQueryWorkflowConvergenceCleanupOutcome::Pending(_) => {
                panic!("workflow convergence fixture retained an unexpected artifact owner")
            }
        })
        .join()
        .expect("foreign-thread workflow cleanup must return recovery authority");

        assert_eq!(failure.identity(), identity);
        assert_eq!(failure.kind(), WorthQueryConvergenceTerminalKind::Converged);
        assert_eq!(failure.counters().cleanup_attempt_count(), 1);
        assert_eq!(failure.counters().cleanup_completion_count(), 0);
        assert_eq!(failure.incumbents().len(), 1);
        assert!(failure.latest_report().is_some());
        assert!(failure.indeterminate_cause().is_none());
        let receipt = match failure.retry() {
            WorthQueryWorkflowConvergenceCleanupOutcome::Complete(receipt) => receipt,
            WorthQueryWorkflowConvergenceCleanupOutcome::Pending(_) => {
                panic!("owner-thread retry retained an unexpected artifact owner")
            }
            WorthQueryWorkflowConvergenceCleanupOutcome::RecoveryRequired(_) => {
                panic!("owner-thread retry did not finalize the workflow convergence terminal")
            }
        };
        assert_eq!(receipt.identity(), identity);
        assert_eq!(receipt.kind(), WorthQueryConvergenceTerminalKind::Converged);
        assert_eq!(receipt.counters().cleanup_attempt_count(), 2);
        assert_eq!(receipt.counters().cleanup_completion_count(), 1);
        assert_eq!(receipt.incumbents().len(), 1);
        assert!(receipt.latest_report().is_some());
    });
}
