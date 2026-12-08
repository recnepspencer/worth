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
    checkpoint_sequence, counted_repack, current_values, expected_values, open_home, placement,
    repack_until_idle, routed_records, seal_sparse_history,
};
use crate::media_case::with_world_serving;
use worth_execution::{
    CancellationToken, ExecutionRequest, ExecutionResourceLease, LeaseRequest, WorkCeilingDenial,
};
use worth_foundational::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_store::physical_runtime::PhysicalSealedPageRepackPassEnd;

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

#[test]
fn sliced_repack_round_defers_trailing_checkpoint_until_round_completion() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-sliced");
    let home = open_home(&location, true);
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    with_world_serving(&home, |serving| {
        let rounds = ROUNDS + 2;
        seal_sparse_history(serving, 0, rounds);
        physical_checkpoint(serving, 0x41);
        let routed = routed_records(serving);
        let ceiling = serving.sealed_repack_ceiling();

        // Fresh runtime (horizon 0): two 1-gen slices complete 1 leading
        // coverage checkpoint total and 0 trailing checkpoints per slice.
        let before_first = checkpoint_sequence(&location);
        let mut first_repacked = 0;
        for _ in 0..2 {
            let pass = serving
                .repack_sealed_pages_within_request_below(&execution, placement(), 1, ceiling)
                .expect("fresh sliced repack succeeds");
            assert_eq!(pass.repacked_generations, 1, "{pass:?}");
            first_repacked += pass.repacked_generations;
        }
        assert_eq!(first_repacked, 2);
        assert_eq!(
            checkpoint_sequence(&location) - before_first,
            1,
            "sliced repack must not run a trailing checkpoint on every 1-gen slice"
        );
        let before_trailing = checkpoint_sequence(&location);
        assert!(
            serving
                .complete_sealed_repack_checkpoint_within_request(&execution)
                .expect("round trailing checkpoint succeeds"),
            "round completion must complete a trailing maintenance checkpoint"
        );
        assert_eq!(
            checkpoint_sequence(&location) - before_trailing,
            1,
            "round completion must execute one trailing maintenance checkpoint"
        );

        // Covered runtime: two more 1-gen slices complete 0 checkpoints, then
        // round completion executes 1 trailing checkpoint.
        let before_second = checkpoint_sequence(&location);
        let mut second_repacked = 0;
        for _ in 0..2 {
            let pass = serving
                .repack_sealed_pages_within_request_below(&execution, placement(), 1, ceiling)
                .expect("covered sliced repack succeeds");
            assert_eq!(pass.repacked_generations, 1, "{pass:?}");
            second_repacked += pass.repacked_generations;
        }
        assert_eq!(second_repacked, 2);
        assert_eq!(
            checkpoint_sequence(&location) - before_second,
            0,
            "covered sliced repack generations must run zero checkpoints"
        );
        let before_second_trailing = checkpoint_sequence(&location);
        assert!(
            serving
                .complete_sealed_repack_checkpoint_within_request(&execution)
                .expect("covered round trailing checkpoint succeeds"),
            "covered round completion must complete a trailing maintenance checkpoint"
        );
        assert_eq!(checkpoint_sequence(&location) - before_second_trailing, 1);

        repack_until_idle(serving);
        assert_eq!(current_values(serving), expected_values(rounds));
        assert_eq!(routed_records(serving), routed);
    });
    drop(home);
}

#[test]
fn work_ceiling_stop_skips_trailing_repack_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-work-stop");
    let home = open_home(&location, true);
    with_world_serving(&home, |serving| {
        seal_sparse_history(serving, 0, ROUNDS + 2);
        physical_checkpoint(serving, 0x42);
        // Prime the recovery horizon so the next repacked generation needs no
        // leading checkpoint; any checkpoint observed would be an unfunded
        // trailing checkpoint.
        let (prime, _) = counted_repack(serving, &location, 1);
        assert_eq!(prime.repacked_generations, 1, "{prime:?}");

        for max_generations in [4_u64, 1_u64] {
            let lease = ExecutionResourceLease::serial(LeaseRequest {
                policy: ExecutionRequestPolicy::new(
                    ExecutionPosture::Serial,
                    DeterminismContract::CanonicalBitwise,
                    ExecutionBudget::new(std::num::NonZeroUsize::MIN, None, Some(2)),
                ),
                cancellation: CancellationToken::new(),
                deadline: None,
            })
            .expect("leased execution with 2-unit work ceiling");
            let before = checkpoint_sequence(&location);
            let outcome = serving.repack_sealed_pages_within_request(
                &ExecutionRequest::leased(&lease),
                placement(),
                max_generations,
            );
            let (pass, stop) = outcome.expect_err("2-unit ceiling must stop after 1st generation");
            assert!(
                matches!(stop, WorkCeilingDenial::Stopped(_)),
                "unexpected denial: {stop:?}"
            );
            assert_eq!(pass.repacked_generations, 1, "{pass:?}");
            assert_ne!(
                pass.end,
                PhysicalSealedPageRepackPassEnd::Refused,
                "stopped pass must not be overwritten to Refused: {pass:?}"
            );
            assert_eq!(
                checkpoint_sequence(&location) - before,
                0,
                "trailing checkpoint must not run after work ceiling tripped (max={max_generations})"
            );
        }
    });
    drop(home);
}
