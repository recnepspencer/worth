use std::ops::Bound::{Excluded, Included, Unbounded};
use worth_execution::{ExecutionRequest, ExecutionWorkCeiling};
use worth_relational::facade::indexes::{RelationalAugmentedIndex, RelationalAugmentedIndexDomain};
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

// Concatenate base-10 digit sequences modulo 2^64. Commutative summation
// would allow an incorrect fold order to pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Digits {
    sequence: u64,
    power: u64,
}
struct Concatenation;
impl RelationalAugmentedIndexDomain<u64> for Concatenation {
    type Summary = Digits;
    fn source_summary(&self, slot: u64) -> Digits {
        Digits {
            sequence: slot % 10,
            power: 10,
        }
    }
    fn combine(&self, left: &Digits, right: &Digits) -> Digits {
        Digits {
            sequence: left
                .sequence
                .wrapping_mul(right.power)
                .wrapping_add(right.sequence),
            power: left.power.wrapping_mul(right.power),
        }
    }
}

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
