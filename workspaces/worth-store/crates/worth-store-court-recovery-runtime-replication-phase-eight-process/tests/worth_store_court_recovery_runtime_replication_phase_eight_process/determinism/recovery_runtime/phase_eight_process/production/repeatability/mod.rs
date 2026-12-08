use crate::process::support::inspection::{assert_matches_history, inspect_closed_store};

#[test]
fn independent_inspections_converge_and_recovery_runtime_identity_changes() {
    let world = crate::phase_eight_process::production::harness::ProcessWorld::start(
        "candidate-publication",
        0,
        1,
    );
    let first_runtime = world.recover("repeat-first");
    let history = world.parent_history();
    let (first_inspector_pid, first_inspection) = inspect_closed_store(&world.writer.root);
    let (second_inspector_pid, second_inspection) = inspect_closed_store(&world.writer.root);
    assert_ne!(first_inspector_pid, second_inspector_pid);
    assert_matches_history(&first_inspection, &history);
    assert_eq!(first_inspection, second_inspection);
    assert_eq!(world.parent_history(), history);

    let second_runtime = world.recover("repeat-second");
    assert_ne!(first_runtime.process_id, second_runtime.process_id);
    assert_eq!(first_runtime.marker.store, second_runtime.marker.store);
    assert_eq!(
        first_runtime.marker.root_generation,
        second_runtime.marker.root_generation
    );
    assert_ne!(first_runtime.marker.runtime, second_runtime.marker.runtime);
    assert_eq!(
        first_runtime.report.counters(),
        second_runtime.report.counters()
    );
}
