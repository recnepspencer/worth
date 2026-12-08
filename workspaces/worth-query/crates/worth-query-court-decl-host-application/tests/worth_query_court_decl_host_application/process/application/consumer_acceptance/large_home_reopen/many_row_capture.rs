//! A Complete capture over many-row commits holds their original frames, not
//! one decoded envelope per uncovered commit. Decoding such a commit takes
//! several times its frame bytes, so retaining every decoded copy made the
//! capture refuse an allowance its frames fit (GAP-019). With the capture
//! refused, no checkpoint ever landed and each reopen replayed every commit.
use super::symbols::{commit, describe, digests, import, open, WorldHome};
use std::num::NonZeroU64;
use worth_execution::ExecutionRequest;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::EntityId;
use worth_store_application::ApplicationHomeCheckpointLimits as Limits;

const COMMITS: usize = 6;
const SYMBOLS_PER_COMMIT: usize = 3_000;
const SYMBOL_BYTES: usize = 64;
/// Admits these frames, one decode in flight and the checkpoint image, but
/// not a decoded copy of every uncovered commit beside them.
const MAINTENANCE_MEMORY_BYTES: u64 = 128 << 20;

fn author(home: &WorldHome, execution: &ExecutionRequest<'_, '_>) -> Vec<EntityId> {
    let runtime = home.home.relational().runtime();
    let main = BranchId("main".into());
    (0..COMMITS)
        .flat_map(|index| {
            let first = index * SYMBOLS_PER_COMMIT;
            let batch = import(first..first + SYMBOLS_PER_COMMIT, SYMBOL_BYTES);
            commit(runtime, execution, &main, batch).expect("import commit")
        })
        .collect()
}

#[test]
fn many_row_commits_checkpoint_within_a_frame_bounded_allowance_and_reopen_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("many-row");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(&location, true, &execution);
    // Due on the first uncovered journal byte, under a bounded upkeep allowance.
    let limits = Limits::new(Limits::default().entries(), NonZeroU64::MIN)
        .with_maintenance_allowance(
            Limits::default().maintenance_work(),
            NonZeroU64::new(MAINTENANCE_MEMORY_BYTES).unwrap(),
        );
    let operation = home.home.checkpoint_operation(limits).unwrap();
    let symbols = author(&home, &execution);
    match operation.automatic_checkpoint_maintenance(&execution) {
        Ok(Some(_)) => {}
        Ok(None) => panic!("the uncovered import is due"),
        Err(cause) => panic!("automatic checkpoint refused: {}", describe(&cause)),
    }
    drop(operation);
    let main = BranchId("main".into());
    let before = digests(
        home.home.relational().runtime(),
        &execution,
        &main,
        &symbols,
    );
    crate::durable_run::world::close(home, &execution);
    let home = open(&location, false, &execution);
    let after = digests(
        home.home.relational().runtime(),
        &execution,
        &main,
        &symbols,
    );
    assert_eq!(after, before);
    crate::durable_run::world::close(home, &execution);
}
