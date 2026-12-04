//! A fixed incoming delta has bounded work and allocations across retained hub degrees.
use crate::branch_merge_dx::{
    home_path,
    item_ledger::{evaluations, measure_aggregate_reads},
    item_ledger_court::{moved, reads_of_a_receipt},
    schema::Edit,
    Stockroom,
};
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};

#[test]
fn incoming_sum_commit_work_follows_the_edit_across_checkpoint_depths() {
    let policy = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let request = &ExecutionRequest::serial(&policy);
    for checkpoints in [1, 10, 100] {
        let sample = |edges: usize| {
            let path = home_path(&format!("sum-{edges}-{checkpoints}"));
            let room = Stockroom::open(Some(path), 0);
            let mut generation = None;
            for _ in 0..checkpoints {
                // Keep checkpoint and commit histories equal. Each commit
                // creates more independent sources in the larger world.
                for _ in 0..100 / checkpoints {
                    room.edit(room.main(), "bolt", Edit::SeedMovements(edges / 100));
                }
                let next = room.checkpoint(request);
                assert!(generation.is_none_or(|previous| next > previous));
                generation = Some(next);
            }
            let room = room.reopened();
            let mut steps = 0;
            let sample = measure_aggregate_reads(|| {
                steps = reads_of_a_receipt(&room, "bolt").aggregate_work_units();
            });
            let expected = (edges as i64 + 1, edges as u64 + 1);
            assert!(!sample.sums.is_empty());
            assert!(sample.sums.iter().all(|answer| *answer == expected));
            // All seeded movements contribute one. The measured edit adds one.
            assert!(!moved(&room, room.main(), "bolt", -(edges as i64 + 2)));
            assert!(moved(&room, room.main(), "bolt", -(edges as i64 + 1)));
            (steps, sample.allocations, sample.bytes)
        };
        let small = sample(100);
        let large = sample(1_000);
        eprintln!("{checkpoints} checkpoints, work units / allocations / bytes, 100 edges {small:?}, 1,000 edges {large:?}");
        assert!(small.0 > 0);
        assert!(
            large.0 * 10 <= small.0 * 11,
            "{checkpoints} checkpoints: {small:?} → {large:?}"
        );
        assert!(
            large.1 * 10 <= small.1 * 11,
            "{checkpoints} checkpoints: {small:?} → {large:?}"
        );
        assert!(
            large.2 * 10 <= small.2 * 11,
            "{checkpoints} checkpoints: {small:?} → {large:?}"
        );
    }
}

#[test]
fn seeded_incoming_deltas_match_the_full_fold_at_both_degrees() {
    use worth_dst::{DstRunner, Seed, Spec};

    let world = |edges: usize| {
        let room = Stockroom::open(None, 0);
        for _ in 0..10 {
            room.edit(room.main(), "bolt", Edit::SeedMovements(edges / 10));
        }
        room
    };
    let small = world(100);
    let large = world(1_000);
    for seed in 0..256 {
        DstRunner::run(&Spec::new(Seed::new(seed), 1_700_000_000, 1), |_, run| {
            let deficit = run.rng().pick(&[1, 2, 17, 31]);
            let sample = |room: &Stockroom, edges: u64| {
                let quantity = -(edges as i64) - deficit;
                let full_fold: i64 = (0..edges).map(|_| 1).chain([quantity]).sum();
                evaluations();
                let sample = measure_aggregate_reads(|| {
                    assert!(!moved(room, room.main(), "bolt", quantity), "seed {seed}");
                });
                assert!(!sample.sums.is_empty(), "seed {seed}");
                assert!(
                    sample
                        .sums
                        .iter()
                        .all(|answer| *answer == (full_fold, edges + 1)),
                    "seed {seed}: {:?}",
                    sample.sums
                );
                *evaluations()
                    .last()
                    .expect("the rule evaluated the refused edit")
            };
            let small = sample(&small, 100).aggregate_work_units();
            let large = sample(&large, 1_000).aggregate_work_units();
            assert!(
                small > 0 && large * 10 <= small * 11,
                "seed {seed}: {small} → {large}"
            );
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap();
    }
}
