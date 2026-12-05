//! A reclaim pass starts from the covering witness the round's trailing
//! repack checkpoint left: the files that round vacated retire under it with
//! no further Store checkpoint, and every current value still reads exactly
//! as published.
use super::super::wal_first_commits::physical_checkpoint;
use super::{
    checkpoint_sequence, counted_repack, current_values, expected_values, open_home, placement,
    routed_records, seal_sparse_history,
};
use crate::media_case::with_world_serving;
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::PhysicalReclaimBudget;

const ROUNDS: u64 = 8;
const SLICES: u64 = 3;

#[test]
fn a_reclaim_pass_after_the_repack_checkpoint_retires_without_another() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-covering-reuse");
    let home = open_home(&location, true);
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    with_world_serving(&home, |serving| {
        seal_sparse_history(serving, 0, ROUNDS);
        physical_checkpoint(serving, 0x71);
        let (prime, _) = counted_repack(serving, &location, 1);
        assert_eq!(prime.repacked_generations, 1, "{prime:?}");
        let routed = routed_records(serving);
        let ceiling = serving.sealed_repack_ceiling();
        for _ in 0..SLICES {
            let pass = serving
                .repack_sealed_pages_within_request_below(&execution, placement(), 1, ceiling)
                .expect("a covered slice is funded");
            assert_eq!(pass.repacked_generations, 1, "{pass:?}");
        }
        assert!(
            serving
                .complete_sealed_repack_checkpoint_within_request(&execution)
                .expect("the round's trailing checkpoint is funded"),
            "the trailing checkpoint completes"
        );
        let before = checkpoint_sequence(&location);
        let reclaimed = serving
            .reclaim_within_request(&execution, PhysicalReclaimBudget::new(64, 64 << 20))
            .unwrap_or_else(|(pass, stop)| panic!("reclaim stopped: {pass:?} {stop:?}"));
        assert!(
            reclaimed.retired_artifacts >= SLICES,
            "the round's vacated files retire: {reclaimed:?}"
        );
        assert_eq!(
            checkpoint_sequence(&location) - before,
            0,
            "the trailing repack checkpoint covers every file the round vacated"
        );
        assert_eq!(current_values(serving), expected_values(ROUNDS));
        assert_eq!(routed_records(serving), routed);
    });
    drop(home);
}
