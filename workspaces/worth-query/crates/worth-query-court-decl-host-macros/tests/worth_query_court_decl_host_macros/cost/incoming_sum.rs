//! A fixed incoming delta has bounded work and allocations across retained hub degrees.
use crate::branch_merge_dx::{
    home_path,
    item_ledger::measure_aggregate_reads,
    item_ledger_court::{moved, reads_of_a_receipt},
    schema::Edit,
    Stockroom,
};

#[test]
fn incoming_sum_commit_work_follows_the_edit_across_checkpoint_depths() {
    for checkpoints in [1, 10, 100] {
        let sample = |edges: usize| {
            let path = home_path(&format!("sum-{edges}-{checkpoints}"));
            let mut room = Stockroom::open(Some(path), 0);
            for _ in 0..checkpoints {
                // Keep checkpoint and commit histories equal. Each commit
                // creates more independent sources in the larger world.
                for _ in 0..100 / checkpoints {
                    room.edit(room.main(), "bolt", Edit::SeedMovements(edges / 100));
                }
                room = room.reopened();
            }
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
