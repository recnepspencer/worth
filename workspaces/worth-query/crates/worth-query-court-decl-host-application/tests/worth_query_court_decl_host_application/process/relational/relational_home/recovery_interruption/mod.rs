//! A killed Store recovery converges to the same relational Home on reopen.

use crate::recovery_interruption::{
    leave_staged_orphan, open_with_yieldpoint, prove_stage, recover_child_at, Stage, STAGE_ENV,
};
use worth_query_testkit_application_oracle::facade::home_opening::HomeOpeningRefused;
use worth_store::physical_runtime::PhysicalRecoveryYieldpointWaitResult;
use worth_store_application::{ApplicationHomeOpenRefusal, RecoveryFailureKind};

#[test]
fn a_recovery_killed_at_each_of_its_stages_recovers_the_same_home_three_times() {
    let script = crate::process_kill::script();
    let request = crate::workload::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    for stage in Stage::UNIFIED_OPEN {
        prove_stage(stage, &script, &execution);
    }
}

#[test]
fn refusal_after_orphan_cleanup_reports_the_removal() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("home");
    let request = crate::workload::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    crate::durable_run::open(&root, &execution)
        .unwrap()
        .close(&execution);
    let orphan = leave_staged_orphan(&root);
    let markers = directory.path();
    std::fs::write(markers.join("cancel"), b"cancel at orphan cleanup").unwrap();

    let stage = Stage::OrphansRemoved;
    let outcome = open_with_yieldpoint(&root, markers, stage, &execution);
    let Err(HomeOpeningRefused::BeforeReadmission(ApplicationHomeOpenRefusal::Physical(refusal))) =
        outcome
    else {
        panic!("expected a physical refusal after removing the orphan");
    };
    assert_eq!(refusal.recovery_effects(), Some(1));
    assert_eq!(
        refusal.recovery_failure().unwrap().kind,
        RecoveryFailureKind::Interrupted {
            stage,
            wait: PhysicalRecoveryYieldpointWaitResult::Cancelled {
                partial_effect_possible: true,
            },
        }
    );
    assert!(!orphan.exists());
    crate::durable_run::open(&root, &execution)
        .unwrap()
        .close(&execution);
}

#[test]
fn recovery_interruption_child() {
    let Some(label) = std::env::var_os(STAGE_ENV) else {
        return;
    };
    recover_child_at(label);
}
