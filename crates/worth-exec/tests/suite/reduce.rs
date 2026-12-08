//! `reduce` combines in a tree fixed by the item count alone.
use worth_exec::{CancellationToken, ChargedBytes, Error, ExecutionBudget, Work};

use crate::policies;

#[test]
fn the_reduction_tree_is_balanced_and_independent_of_threads() {
    let items: Vec<String> = (0..5).map(|at| at.to_string()).collect();
    for policy in policies() {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let tree = work.reduce(items.clone(), |_, left, right| {
            Ok::<_, Error>(format!("({left}{right})"))
        });
        assert_eq!(tree, Ok(Some("(((01)(23))4)".to_owned())), "{policy:?}");
    }
}

#[test]
fn a_floating_point_sum_is_bit_identical_under_every_policy() {
    let items: Vec<f64> = (1..=10_000).map(|at| 1.0 / f64::from(at)).collect();
    let sum = |policy| {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let total = work
            .reduce(items.clone(), |work, left, right| {
                work.charge(1, ChargedBytes::ZERO)?;
                Ok::<_, Error>(left + right)
            })
            .unwrap()
            .unwrap();
        (total.to_bits(), work.ledger())
    };
    let serial = sum(policies()[0]);
    assert_eq!(serial.1.work_units(), 9_999, "one combine per merged pair");
    for policy in policies() {
        assert_eq!(sum(policy), serial, "{policy:?}");
    }
}

#[test]
fn reducing_nothing_or_one_item_combines_nothing() {
    let work = Work::new(
        policies()[3],
        ExecutionBudget::UNLIMITED,
        CancellationToken::never(),
    );
    let combine = |_: &Work, left: &u8, right: &u8| Ok::<_, Error>(left + right);
    assert_eq!(work.reduce(Vec::new(), combine), Ok(None));
    assert_eq!(work.reduce(vec![7], combine), Ok(Some(7)));
}
