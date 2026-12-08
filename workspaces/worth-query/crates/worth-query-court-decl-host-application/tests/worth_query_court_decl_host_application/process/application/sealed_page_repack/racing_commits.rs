//! Commits that race repack passes move the root between a repack's
//! selection, preparation and plan. A repack reuses its scan only under the
//! root it was read under: preparation reads the generation again under a
//! newer root, and a plan whose root moved refuses, so a pass may end
//! `Refused` but never relocates a record the current root no longer holds
//! there, nor drops or duplicates one.
use super::super::wal_first_commits::{completed, payload, payload_of, prepare};
use super::{
    current_values, expected_values, open_home, repack_pass, routed_records, seal_sparse_history,
};
use crate::media_case::with_world_serving;
use worth_store::physical_runtime::{
    CompletedPhysicalMutation, PhysicalMutationOutcome, PhysicalMutationPreparationSuccess,
    PhysicalSealedPageRepackPassEnd, ServingPhysicalRuntime,
};

const ROUNDS: u64 = 6;
const COMMITS: u8 = 24;
/// Pause between a refused append attempt and the next, so retries do not
/// exhaust the live idempotency bindings while a repack holds the scope.
const RETRY_PAUSE: std::time::Duration = std::time::Duration::from_millis(20);

/// Appends one record, retrying while a repack in progress holds the scope
/// it would publish under: a refused attempt proved no effect, and each
/// attempt presents fresh idempotency material.
fn append_past_repacks(
    serving: &ServingPhysicalRuntime,
    material: [u8; 32],
    bytes: &[u8],
) -> CompletedPhysicalMutation {
    for attempt in 0..=u8::MAX {
        let mut material = material;
        material[1] = attempt;
        let PhysicalMutationPreparationSuccess::Prepared(prepared) =
            prepare(serving, material, bytes)
        else {
            panic!("a fresh append prepares");
        };
        match prepared.execute() {
            PhysicalMutationOutcome::ProvenNoEffect(_) => std::thread::sleep(RETRY_PAUSE),
            outcome => return completed(outcome),
        }
    }
    unreachable!("an append completes within 256 attempts")
}

#[test]
fn commits_racing_repacks_never_let_one_drop_or_duplicate_a_record() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("repack-racing-commits");
    let home = open_home(&location, true);
    with_world_serving(&home, |serving| {
        seal_sparse_history(serving, 0, ROUNDS);
        let routed = routed_records(serving);
        let (committed, ends) = std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                (0..COMMITS)
                    .map(|step| {
                        let mut material = [0x7c; 32];
                        material[0] = step;
                        let record = append_past_repacks(serving, material, &payload(step, 600));
                        (step, record.persisted_records()[0])
                    })
                    .collect::<Vec<_>>()
            });
            let mut ends = Vec::new();
            while !writer.is_finished() {
                ends.push(repack_pass(serving, 2).end);
                std::thread::sleep(RETRY_PAUSE);
            }
            (writer.join().unwrap(), ends)
        });
        assert!(!ends.is_empty());
        // Once nothing races it, repacking drains every sparse generation.
        while repack_pass(serving, 64).end != PhysicalSealedPageRepackPassEnd::Idle {}
        assert_eq!(current_values(serving), expected_values(ROUNDS));
        assert_eq!(routed_records(serving), routed + usize::from(COMMITS));
        for (step, record) in committed {
            assert_eq!(payload_of(serving, record), Some(payload(step, 600)));
        }
    });
    drop(home);
}
