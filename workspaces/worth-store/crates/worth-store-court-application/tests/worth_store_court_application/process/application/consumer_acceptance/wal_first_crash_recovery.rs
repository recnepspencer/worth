//! WAL-first commits are acknowledged after the WAL barrier and published only
//! by checkpoint. A crash (the Home dropped without close) at any point of the
//! committed chain must recover every acknowledged commit from the WAL: a
//! commit without a checkpoint-compacted binding replays as `Indeterminate ->
//! Apply`, and a checkpoint in the middle of the chain leaves the published
//! prefix in the root and the rest to redo.
use super::{checkpoint, commit, create_record, open_budgeted, read_entity};
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::EntityId;

/// A small working set keeps reads on the Store rather than Relational caches.
fn budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 128 * 1024,
        historical_working_set_bytes: 128 * 1024,
        max_in_flight_fill_bytes: 128 * 1024,
        streaming_window_bytes: 16 * 1024,
    }
}

type Acknowledged = Vec<(EntityId, Option<String>)>;

/// Commits `count` single-row creates starting at `first`, returning what each
/// acknowledged commit reads immediately after its acknowledgement.
fn commit_rows(
    home: &super::WorldHome,
    execution: &ExecutionRequest<'_, '_>,
    first: usize,
    count: usize,
) -> Acknowledged {
    let runtime = home.home.relational().runtime();
    let main = BranchId("main".into());
    (first..first + count)
        .flat_map(|row| commit(runtime, execution, &main, create_record(row, 1, 48)).entities())
        .map(|entity| {
            let value = read_entity(runtime, execution, &main, entity);
            assert!(value.is_some(), "an acknowledged commit reads immediately");
            (entity, value)
        })
        .collect()
}

fn assert_recovered(
    home: &super::WorldHome,
    execution: &ExecutionRequest<'_, '_>,
    rows: &Acknowledged,
) {
    let runtime = home.home.relational().runtime();
    let main = BranchId("main".into());
    for (entity, value) in rows {
        assert_eq!(
            &read_entity(runtime, execution, &main, *entity),
            value,
            "every acknowledged WAL-first commit survives the crash"
        );
    }
}

#[test]
fn acknowledged_wal_first_commits_without_any_checkpoint_recover_after_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("wal-first-no-checkpoint");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let acknowledged = {
        let home = open_budgeted(&location, budget(), true, &execution);
        checkpoint(&home, &execution);
        let rows = commit_rows(&home, &execution, 0, 12);
        // Crash: no checkpoint and no clean close after twelve commits.
        drop(home);
        rows
    };
    let home = open_budgeted(&location, budget(), false, &execution);
    assert_recovered(&home, &execution, &acknowledged);
    // Recovery published the chain; later commits stack on it.
    let more = commit_rows(&home, &execution, 12, 3);
    assert_recovered(&home, &execution, &acknowledged);
    assert_recovered(&home, &execution, &more);
    crate::durable_run::world::close(home, &execution);
}

#[test]
fn a_checkpoint_mid_chain_then_a_crash_recovers_the_published_prefix_and_the_wal_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("wal-first-mid-checkpoint");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let acknowledged = {
        let home = open_budgeted(&location, budget(), true, &execution);
        let mut rows = commit_rows(&home, &execution, 0, 6);
        checkpoint(&home, &execution);
        rows.extend(commit_rows(&home, &execution, 6, 6));
        drop(home);
        rows
    };
    let home = open_budgeted(&location, budget(), false, &execution);
    assert_recovered(&home, &execution, &acknowledged);
    crate::durable_run::world::close(home, &execution);
    // A clean close published every commit; a plain reopen needs no redo.
    let home = open_budgeted(&location, budget(), false, &execution);
    assert_recovered(&home, &execution, &acknowledged);
    crate::durable_run::world::close(home, &execution);
}
