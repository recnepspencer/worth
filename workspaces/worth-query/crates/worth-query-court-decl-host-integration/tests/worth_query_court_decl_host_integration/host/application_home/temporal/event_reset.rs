//! Query delivers real commits to all three managed mutation-driven clocks.
use super::*;
use std::time::Duration;
use temporal::domain::WorthQueryTemporalCondition as Condition;
use worth_query_host::facade::runtime::time::{ControlledTime, RawClockAdapter};
use worth_query_testkit_host::facade::host::temporal_conditional_operation::writeback_grant::WriteSummary;

#[test]
fn relational_mutations_reset_debounce_and_stale_after_but_keep_the_throttle_window() {
    use primary_graph::WorthQueryConditionalClockObservationOutcome::Accepted;
    const WINDOW: u64 = 100_000_000;
    for (condition, fires_at_110) in [
        (Condition::debounce(WINDOW), false),
        (Condition::throttle(WINDOW), true),
        (Condition::stale_after(WINDOW), false),
    ] {
        let lease = checkpoint_capture::lease(128 << 20);
        let execution = worth_execution::ExecutionRequest::leased(&lease);
        let home = with_bootstrap_advancement_from_request(execution, |phase| {
            temporal::directory::event_reset_memory_request(condition).open_in_advancement(&phase)
        })
        .unwrap()
        .unwrap();
        let app = home.runtime();
        let installed = app.conditional::<TemporalConditional>().unwrap();
        let installed = installed.as_ref().as_ref().unwrap();
        let clock = ControlledTime::at_unix_secs(0);
        let scope = temporal::request_scope();
        let principal = temporal::block_on(
            temporal::admit_identity_adapter(app.installed_schema()).authenticate((), &scope),
        )
        .unwrap();
        let session = home.session(&principal);
        let mutate = |key, gate: &str| {
            session
                .run_governed_with_key(
                    WriteSummary {
                        intent: "intent-1".into(),
                        text: "payload".into(),
                        revoke: false,
                        gate: Some(gate.into()),
                        rearm_at_revision: None,
                    },
                    &key,
                )
                .unwrap();
        };
        let step = |sequence| {
            installed
                .clock_control
                .push(sequence, clock.read_monotonic_ticks().0);
            let Accepted(receipt) = observe(&home, &execution) else {
                panic!("named clock refused {condition:?}");
            };
            assert_eq!(receipt.failed_operation_count(), 0);
            (
                receipt.authoritative_commit_count(),
                receipt.committed_operation_count(),
            )
        };

        mutate(1, "blocked");
        assert_eq!(step(1), (1, 0));
        clock.advance(Duration::from_millis(60));
        mutate(2, "ready");
        assert_eq!(step(2), (1, 0));
        clock.advance(Duration::from_millis(50));
        assert_eq!(step(3).1, usize::from(fires_at_110));
        clock.advance(Duration::from_millis(55));
        assert_eq!(step(4).1, 1);
        assert_eq!(step(5).1, 1, "one occurrence committed for {condition:?}");
    }
}

#[test]
fn separate_gate_edits_rearm_query_debounce_without_rearming_for_a_non_gate_edit() {
    use primary_graph::WorthQueryConditionalClockObservationOutcome::Accepted;

    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        temporal::directory::event_reset_memory_request(Condition::debounce(100_000_000))
            .open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap();
    let app = home.runtime();
    let installed = app.conditional::<TemporalConditional>().unwrap();
    let installed = installed.as_ref().as_ref().unwrap();
    let scope = temporal::request_scope();
    let principal = temporal::block_on(
        temporal::admit_identity_adapter(app.installed_schema()).authenticate((), &scope),
    )
    .unwrap();
    let session = home.session(&principal);
    let edit_gate_record = |key, text: &str, gate: Option<&str>| {
        session
            .run_governed_with_key(
                WriteSummary {
                    intent: "intent-2".into(),
                    text: text.into(),
                    revoke: false,
                    gate: gate.map(str::to_owned),
                    rearm_at_revision: None,
                },
                &key,
            )
            .unwrap();
    };
    let step = |sequence, millis: u64| {
        installed.clock_control.push(sequence, millis * 1_000_000);
        let Accepted(receipt) = observe(&home, &execution) else {
            panic!("expected an accepted Query clock observation");
        };
        assert_eq!(receipt.failed_operation_count(), 0);
        (
            receipt.due_wake_count(),
            receipt.committed_operation_count(),
            receipt.authoritative_commit_count(),
        )
    };

    edit_gate_record(1, "payload", Some("first"));
    assert_eq!(step(1, 0), (0, 0, 1));
    edit_gate_record(2, "payload", Some("second"));
    edit_gate_record(3, "payload", Some("third"));
    assert_eq!(step(2, 60), (0, 0, 2));
    assert_eq!(step(3, 105), (0, 0, 0));

    edit_gate_record(4, "non-gate edit", None);
    assert_eq!(step(4, 120), (0, 0, 1));
    assert_eq!(step(5, 159), (0, 0, 0));
    assert_eq!(step(6, 160), (1, 1, 0));
}
