use worth_store_recovery_runtime::{
    RecoveryReportDenialCause, RecoveryReportEnvelope, RecoveryReportOutcome,
};

use crate::phase_eight_process::history::physical_history::ParentPhysicalHistory;

pub(crate) fn assert_runtime_matches_history(
    runtime: &RecoveryReportEnvelope,
    history: &ParentPhysicalHistory,
    memory_budget_bytes: u64,
) {
    let outcome = runtime.outcome();
    let store_identity = runtime.store_identity();
    let root_generation = runtime.root_generation();
    if outcome != RecoveryReportOutcome::Refused {
        assert!(
            store_identity.is_some(),
            "{outcome:?} omitted the Store identity"
        );
        assert_eq!(store_identity, history.evidence.selector_store_identity);
    }
    if root_generation.is_some() {
        assert_eq!(root_generation, history.current_root_generation());
    }

    match outcome {
        RecoveryReportOutcome::Recovered => {
            assert!(
                root_generation.is_some(),
                "recovery omitted the root generation"
            );
            let peak = runtime.counters().peak_recovery_bytes();
            assert!(
                (1..memory_budget_bytes).contains(&peak),
                "recovery used {peak} bytes with a {memory_budget_bytes}-byte budget",
            );
            assert!(history.artifact_count > 0);
            assert!(history.bytes_read > 0);
        }
        RecoveryReportOutcome::Refused => {
            assert!(matches!(
                runtime.denial_cause(),
                Some(RecoveryReportDenialCause::Refused(_))
            ));
            assert_eq!(store_identity, None);
            assert_eq!(root_generation, None);
            assert_eq!(runtime.counters().recovery_effects(), 0);
        }
        RecoveryReportOutcome::Blocked => {
            assert!(matches!(
                runtime.denial_cause(),
                Some(RecoveryReportDenialCause::Blocked(_))
            ));
            assert_eq!(runtime.counters().cleanup_performed(), 0);
            assert_eq!(runtime.counters().cleanup_deferred(), 0);
        }
        RecoveryReportOutcome::PublicationIndeterminate => {
            assert_eq!(
                runtime.denial_cause(),
                Some(RecoveryReportDenialCause::PublicationSettlementIndeterminate)
            );
            assert_eq!(root_generation, None);
            assert!(runtime.counters().recovery_effects() > 0);
        }
    }
}
