use crate::phase_eight_process::production::harness::{
    assert_recovered_frontier, C8_RECOVERY_MEMORY_BUDGET_BYTES,
};
use crate::process::support::inspection::{assert_matches_history, inspect_closed_store};

#[test]
fn recovery_and_store_inspection_agree_across_processes() {
    let world = crate::phase_eight_process::production::harness::ProcessWorld::start(
        "candidate-publication",
        0,
        1,
    );
    let (dead_inspector_pid, dead_bytes) = inspect_closed_store(&world.writer.root);
    assert_matches_history(&dead_bytes, &world.writer.history);

    let runtime = world.recover("production");
    let history = world.parent_history();
    let (reopened_inspector_pid, reopened_bytes) = inspect_closed_store(&world.writer.root);
    assert_matches_history(&reopened_bytes, &history);
    assert_recovered_frontier(&runtime, &history, C8_RECOVERY_MEMORY_BUDGET_BYTES);
    assert_eq!(
        world.parent_history(),
        history,
        "inspection modified the reopened Store"
    );

    let pids = std::collections::BTreeSet::from([
        world.writer.process_id,
        dead_inspector_pid,
        runtime.process_id,
        reopened_inspector_pid,
    ]);
    assert_eq!(pids.len(), 4, "each role must use a fresh process");
}
