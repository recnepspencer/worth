//! A covered repack commits WAL-first: after its own WAL flush its root step
//! stays in memory, so one slice creates, replaces and synchronizes no data,
//! root or catalog file and no directory, and the next checkpoint publishes
//! every relocation of the round as one root. Repacks left only in the WAL,
//! between WAL-first appends and with no checkpoint after them, recover after
//! a crash: recovery replays the whole chain, membership-only vacates of empty
//! generations included, and the recovered runtime keeps repacking.
use super::super::wal_first_commits::{append, payload, payload_of, physical_checkpoint};
use super::{
    anchor, counted_repack, current_values, expected_values, open_home, placement, publish,
    repack_until_idle, routed_records, seal_sparse_history,
};
use crate::media_case::with_world_serving;
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{PhysicalSealedPageRepackPass, ServingPhysicalRuntime};
use worth_store_physical_format::PersistedRecordIdentity;

const ROUNDS: u64 = 8;
const SLICES: u64 = 3;
const APPEND_BYTES: usize = 96;

/// One sliced repack of at most one generation under `ceiling`.
fn slice(
    serving: &ServingPhysicalRuntime,
    ceiling: Option<worth_store::physical_runtime::PhysicalSealedRepackCeiling>,
) -> PhysicalSealedPageRepackPass {
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    serving
        .repack_sealed_pages_within_request_below(&execution, placement(), 1, ceiling)
        .expect("a covered slice is funded")
}

/// Seals sparse history, then primes the retained recovery horizon with one
/// counted pass, so every older generation repacks without a checkpoint.
fn primed(serving: &ServingPhysicalRuntime, location: &std::path::Path, key: u8) {
    seal_sparse_history(serving, 0, ROUNDS);
    physical_checkpoint(serving, key);
    let (prime, _) = counted_repack(serving, location, 1);
    assert_eq!(prime.repacked_generations, 1, "{prime:?}");
}

#[test]
fn a_covered_repack_slice_flushes_only_its_own_wal_member() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-wal-first-media");
    let home = open_home(&location, true);
    let observer = home.home.storage().media_counter_observer();
    with_world_serving(&home, |serving| {
        primed(serving, &location, 0x61);
        // The WAL segment the slices' members land in already exists.
        let warm = append_indexed(serving, 0xfe);
        let routed = routed_records(serving);
        let ceiling = serving.sealed_repack_ceiling();
        for step in 0..SLICES {
            let before = observer.snapshot();
            let pass = slice(serving, ceiling);
            let after = observer.snapshot();
            assert_eq!(pass.repacked_generations, 1, "slice {step}: {pass:?}");
            let cost = (
                after.full_syncs() - before.full_syncs(),
                after.barrier_syncs() - before.barrier_syncs(),
                after.directory_syncs() - before.directory_syncs(),
                after.replacements() - before.replacements(),
                after.created_files() - before.created_files(),
            );
            assert_eq!(
                cost,
                (1, 0, 0, 0, 0),
                "slice {step}: one strict WAL flush and no file, root or directory effect \
                 (full, barrier, directory syncs, replacements, created files)"
            );
        }
        // Serving reads the relocations from the committed root before any
        // checkpoint publishes it.
        assert_eq!(current_values(serving), expected_values(ROUNDS));
        assert_eq!(routed_records(serving), routed);
        assert_appended(serving, &[(0xfe, warm)]);
        let request = crate::workload::serial_request();
        let execution = ExecutionRequest::serial(&request);
        assert!(
            serving
                .complete_sealed_repack_checkpoint_within_request(&execution)
                .expect("the round's trailing checkpoint is funded"),
            "the trailing checkpoint publishes the round's relocations"
        );
        assert_eq!(current_values(serving), expected_values(ROUNDS));
        assert_eq!(routed_records(serving), routed);
    });
    drop(home);
}

/// Appends WAL-first record `index` and returns its identity.
fn append_indexed(serving: &ServingPhysicalRuntime, index: u8) -> PersistedRecordIdentity {
    let mut material = [0x6d; 32];
    material[0] = index;
    append(serving, material, &payload(index, APPEND_BYTES)).persisted_records()[0]
}

fn assert_appended(serving: &ServingPhysicalRuntime, appended: &[(u8, PersistedRecordIdentity)]) {
    for (index, record) in appended {
        assert_eq!(
            payload_of(serving, *record),
            Some(payload(*index, APPEND_BYTES)),
            "appended record {index} survives"
        );
    }
}

#[test]
fn repacks_pending_in_the_wal_between_appends_recover_after_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-wal-first-crash");
    let home = open_home(&location, true);
    let (routed, appended) = with_world_serving(&home, |serving| {
        primed(serving, &location, 0x62);
        let ceiling = serving.sealed_repack_ceiling();
        let mut appended = Vec::new();
        let mut repacked = 0;
        // Every remaining covered generation, empty ones included, repacks
        // between WAL-first appends; nothing publishes the chain.
        for index in 0..u8::MAX {
            appended.push((index, append_indexed(serving, index)));
            let pass = slice(serving, ceiling);
            repacked += pass.repacked_generations;
            if pass.repacked_generations == 0 {
                break;
            }
        }
        assert!(
            repacked >= 2,
            "the chain carries several repacks: {repacked}"
        );
        assert_eq!(current_values(serving), expected_values(ROUNDS));
        assert_appended(serving, &appended);
        (routed_records(serving), appended)
    });
    // Crash: no checkpoint and no close after the chain.
    drop(home);
    let home = open_home(&location, false);
    with_world_serving(&home, |serving| {
        assert_eq!(current_values(serving), expected_values(ROUNDS));
        assert_eq!(routed_records(serving), routed);
        assert_appended(serving, &appended);
        // The recovered runtime repacks what recovery left sparse, and its
        // files retire through the ordinary checkpointed passes.
        repack_until_idle(serving);
        seal_sparse_history(serving, ROUNDS, 1);
        assert_eq!(current_values(serving), expected_values(ROUNDS + 1));
    });
    drop(home);
    let home = open_home(&location, false);
    with_world_serving(&home, |serving| {
        assert_eq!(current_values(serving), expected_values(ROUNDS + 1));
        assert_appended(serving, &appended);
    });
    drop(home);
}

#[test]
fn collapsed_wal_first_vacate_chain_recovers_after_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-wal-first-collapsed-crash");
    let home = open_home(&location, true);
    let (expected, routed, appended) = with_world_serving(&home, |serving| {
        primed(serving, &location, 0x63);
        let ceiling = serving.sealed_repack_ceiling();
        let mut appended = Vec::new();
        let mut repacked = 0;
        for index in 0..u8::MAX {
            appended.push((index, append_indexed(serving, index)));
            let pass = slice(serving, ceiling);
            repacked += pass.repacked_generations;
            if pass.repacked_generations == 0 {
                break;
            }
        }
        assert!(
            repacked >= 2,
            "the WAL-first chain carries empty and live repacks: {repacked}"
        );
        // An anchored update releasing a prior value forces
        // publish_committed_chain to collapse the WAL-first chain onto media
        // without completing a new checkpoint.
        publish(serving, anchor("churned", 0), ROUNDS, 100);
        let expected = current_values(serving);
        assert_appended(serving, &appended);
        (expected, routed_records(serving), appended)
    });
    // Crash: collapsed root is on media with no checkpoint covering the chain.
    drop(home);
    let home = open_home(&location, false);
    with_world_serving(&home, |serving| {
        assert_eq!(current_values(serving), expected);
        assert_eq!(routed_records(serving), routed);
        assert_appended(serving, &appended);
    });
    drop(home);
}
