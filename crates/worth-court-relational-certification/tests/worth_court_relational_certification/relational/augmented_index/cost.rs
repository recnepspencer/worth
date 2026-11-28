use super::*;
use std::ops::Bound::{Excluded, Unbounded};
use worth_execution::ExecutionWorkCeiling;

fn expected(range: std::ops::Range<u64>) -> Digits {
    let count = (range.end - range.start) as u32;
    let sequence = range.fold(0u64, |n, slot| n.wrapping_mul(10).wrapping_add(slot % 10));
    Digits {
        sequence,
        power: 10u64.wrapping_pow(count),
    }
}

#[test]
fn range_fold_preserves_key_order_after_rotations_and_uses_only_boundary_paths() {
    let serial = serial_request();
    let request = ExecutionRequest::serial(&serial);
    for count in [127, 4095u32] {
        let slots = (0..count).map(|i| u64::from((i * 37) % count));
        let build = RelationalAugmentedIndex::build(Concatenation, slots, request).unwrap();
        let count = u64::from(count);
        let ((), report) = ExecutionWorkCeiling::new(None)
            .run_with_checkpoint(None, Some(&serial), |cx| {
                let work = cx.work_loan(&request).unwrap();
                assert_eq!(build.root_summary(&work).unwrap(), Some(expected(0..count)));
                assert_eq!(build.summary(.., &work).unwrap(), Some(expected(0..count)));
                assert_eq!(
                    build
                        .summary((Excluded(2), Included(count - 4)), &work)
                        .unwrap(),
                    Some(expected(3..count - 3))
                );
                assert_eq!(
                    build.summary((Unbounded, Excluded(8)), &work).unwrap(),
                    Some(expected(0..8))
                );
                assert_eq!(
                    build
                        .summary((Included(count - 3), Unbounded), &work)
                        .unwrap(),
                    Some(expected(count - 3..count))
                );
                assert_eq!(
                    build.summary((Included(9), Excluded(4)), &work).unwrap(),
                    None
                );
                assert_eq!(build.summary(count.., &work).unwrap(), None);
            })
            .unwrap();
        assert!(report.charged_work() <= 100 * u64::from(count.ilog2()));
    }
}
