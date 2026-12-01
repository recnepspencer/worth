//! Issue #423: bindings an uncheckpointed WAL reopens as WAL-bound history have
//! no live owner. Each retires once a covering checkpoint compacts past its
//! lease, so repeated uncheckpointed close/reopen cycles never accumulate
//! bindings toward the live-binding bound.
use super::*;

const CYCLES: u8 = 3;
const APPENDS_PER_CYCLE: u8 = 4;
/// `IdempotencyRetentionGenerations(4)` leases expire four checkpoints later.
const RETIREMENT_CHECKPOINTS: u8 = 5;

#[test]
fn bindings_reopened_from_an_uncheckpointed_wal_retire_after_a_covering_checkpoint_past_their_lease(
) {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("store");
    let (_, placement, _) = configuration();
    let mut serving = serving_from_initialization(&root);
    let mut checkpoint_key = 0_u8;
    for cycle in 0..CYCLES {
        let submission = serving.certification_record_submission();
        for append in 0..APPENDS_PER_CYCLE {
            let material = [cycle * APPENDS_PER_CYCLE + append + 1; 32];
            let key = submission
                .issue_idempotency_key(
                    worth_store::physical_runtime::PhysicalMutationIdempotencyMaterial::new(
                        material,
                    ),
                )
                .unwrap();
            let prepared = prepare(&submission, placement, key, b"uncheckpointed");
            synchronize(&submission, append_one(&submission, prepared));
        }
        drop(submission);
        serving.close();
        serving = serving_from_open(&root);
        let counts: Vec<u64> = (0..RETIREMENT_CHECKPOINTS)
            .map(|_| {
                checkpoint_key += 1;
                success_checkpoint(&serving, checkpoint_key)
                    .binding_compaction()
                    .binding_count()
            })
            .collect();
        assert_eq!(
            counts[0],
            u64::from(APPENDS_PER_CYCLE),
            "cycle {cycle} reopens exactly its own WAL-bound bindings: {counts:?}"
        );
        assert_eq!(
            counts.last(),
            Some(&0),
            "cycle {cycle} retires them once their leases expire: {counts:?}"
        );
    }
    serving.close();
}
