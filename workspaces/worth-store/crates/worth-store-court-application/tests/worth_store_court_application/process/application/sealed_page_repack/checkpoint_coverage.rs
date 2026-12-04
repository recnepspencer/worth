//! A repack checkpoints before its steps only when the retained recovery
//! horizon does not cover the generation it vacates, and a pass that vacated
//! anything checkpoints once after them so reclaim can retire it. A fresh
//! runtime's horizon covers nothing, so its first pass completes both; every
//! generation sealed before a pass's checkpoints then repacks under the
//! trailing one alone, and a generation sealed after them forces a leading
//! checkpoint again. No record is dropped or duplicated either way.
//!
//! A counted pass starts after an explicit checkpoint has settled the
//! idempotency bindings the history admitted, so the Home's own checkpoint
//! cadence does not fire inside the count. An explicit checkpoint is not a
//! maintenance checkpoint and leaves the recovery horizon unchanged.
use super::super::wal_first_commits::physical_checkpoint;
use super::{
    counted_repack, current_values, expected_values, open_home, repack_until_idle, routed_records,
    seal_sparse_history,
};
use crate::media_case::with_world_serving;

const ROUNDS: u64 = 6;

#[test]
fn generations_sealed_before_a_pass_checkpoint_repack_without_another() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-covered");
    let home = open_home(&location, true);
    with_world_serving(&home, |serving| {
        seal_sparse_history(serving, 0, ROUNDS);
        physical_checkpoint(serving, 0x21);
        let routed = routed_records(serving);
        let (first, checkpoints) = counted_repack(serving, &location, 1);
        assert_eq!(first.repacked_generations, 1, "{first:?}");
        assert_eq!(
            checkpoints, 2,
            "a fresh runtime's horizon covers nothing: its first pass checkpoints before and after"
        );
        let (later, checkpoints) = counted_repack(serving, &location, 64);
        assert!(
            later.repacked_generations >= 1,
            "older sparse generations remain: {later:?}"
        );
        assert_eq!(
            checkpoints, 1,
            "generations sealed before the first pass's checkpoints repack under the trailing one alone"
        );
        // Draining ends in a pass that vacates nothing. The Home's own
        // cadence may then checkpoint for the unretired files, so only the
        // pass's result is checked.
        repack_until_idle(serving);
        assert_eq!(current_values(serving), expected_values(ROUNDS));
        assert_eq!(routed_records(serving), routed);
    });
    drop(home);
}

#[test]
fn a_generation_sealed_after_the_retained_horizon_forces_a_checkpoint_first() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-uncovered");
    let home = open_home(&location, true);
    with_world_serving(&home, |serving| {
        seal_sparse_history(serving, 0, ROUNDS);
        assert!(repack_until_idle(serving) >= 2);
        // These generations are sealed by WAL members past every checkpoint
        // this runtime's maintenance completed.
        seal_sparse_history(serving, ROUNDS, ROUNDS);
        physical_checkpoint(serving, 0x22);
        let routed = routed_records(serving);
        // One pass vacates every sparse generation, the new ones included;
        // older relocations the new rounds emptied are already covered.
        let (pass, checkpoints) = counted_repack(serving, &location, 64);
        assert!(pass.repacked_generations >= 1, "{pass:?}");
        assert_eq!(
            checkpoints, 2,
            "a generation past the horizon is vacated only after a leading checkpoint"
        );
        repack_until_idle(serving);
        assert_eq!(current_values(serving), expected_values(2 * ROUNDS));
        assert_eq!(routed_records(serving), routed);
    });
    drop(home);
}

#[test]
fn a_reopened_runtime_checkpoints_before_its_first_repack() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-reopened");
    let request = crate::workload::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    let home = open_home(&location, true);
    with_world_serving(&home, |serving| {
        seal_sparse_history(serving, 0, ROUNDS);
        physical_checkpoint(serving, 0x31);
    });
    crate::durable_run::world::close(home, &execution);
    let home = open_home(&location, false);
    with_world_serving(&home, |serving| {
        let (pass, checkpoints) = counted_repack(serving, &location, 1);
        assert_eq!(pass.repacked_generations, 1, "{pass:?}");
        assert_eq!(
            checkpoints, 2,
            "the horizon is this runtime's own: a checkpoint on disk is not retained"
        );
        assert_eq!(current_values(serving), expected_values(ROUNDS));
    });
    drop(home);
}
