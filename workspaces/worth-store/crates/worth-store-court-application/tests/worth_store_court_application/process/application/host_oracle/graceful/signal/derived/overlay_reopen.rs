//! Readmission uses the actual World branch source for cache misses.
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_execution::ExecutionRequest;
use worth_store_testkit_application_oracle::{home_opening, world_home};

#[test]
fn cold_overlay_hits_skip_evaluation_and_corruption_recomputes_on_the_original_branch() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let expected = world_home::reference_signal_value(&execution);

    let open = || {
        world_home::open_with_derived_signal(
            home_opening::request(
                directory.path(),
                crate::workload::runtime_builder(crate::schema_transition::SOURCE),
            ),
            &execution,
        )
        .unwrap()
    };

    let calls = AtomicUsize::new(0);
    let fixture = open();
    drop(fixture.bootstrap_root(&execution));
    assert_eq!(
        fixture.read_derived_signal_overlay(&execution, &calls),
        expected
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let reference = fixture.persist_derived_signal_overlay(&execution, expected);
    close(fixture, &execution);

    let fixture = open();
    assert_eq!(
        fixture.read_derived_signal_overlay(&execution, &calls),
        expected
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1, "reopened page was used");
    close(fixture, &execution);

    let incarnation = reference.incarnation();
    let path = directory.path().join(format!(
        "families/signal-overlays/{:016x}-{:016x}/00000000.page",
        incarnation.owner().slot().get(),
        incarnation.ordinal(),
    ));
    let mut bytes = std::fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(path, bytes).unwrap();

    let fixture = open();
    assert_eq!(
        fixture.read_derived_signal_overlay(&execution, &calls),
        expected
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "corruption forced the evaluator"
    );
    close(fixture, &execution);
}

fn close(fixture: world_home::WorldHomeFixture, request: &ExecutionRequest<'_, '_>) {
    let outcome = fixture
        .home
        .close(request)
        .unwrap_or_else(|cause| panic!("actual Home close: {:?}", cause.reason()));
    assert!(matches!(
        outcome,
        worth_store_application::ApplicationHomeCloseOutcome::Closed {
            checkpoint: Ok(_),
            ..
        }
    ));
}
