//! Ceilings refuse at the same item, with the same ledger, under every policy.
use worth_exec::{CancellationToken, ChargedBytes, Error, ExecutionBudget, Work};

use crate::policies;

#[test]
fn a_work_ceiling_refuses_the_item_that_crosses_it() {
    let items: Vec<u64> = vec![10; 50];
    for policy in policies() {
        let work = Work::new(
            policy,
            ExecutionBudget::new(Some(95), None),
            CancellationToken::never(),
        );
        let answer = work.map_ordered(&items, |work, &units| {
            work.charge(units, ChargedBytes::ZERO)?;
            Ok::<_, Error>(units)
        });
        assert_eq!(
            answer,
            Err(Error::WorkCeilingReached { ceiling: 95 }),
            "{policy:?}"
        );
        assert_eq!(
            work.ledger().work_units(),
            90,
            "the refused charge is not accounted"
        );
    }
}

#[test]
fn a_byte_ceiling_refuses_without_accounting_the_refused_charge() {
    let budget = ExecutionBudget::new(None, Some(ChargedBytes::new(100)));
    let work = Work::new(policies()[0], budget, CancellationToken::never());
    work.charge(1, ChargedBytes::new(60)).unwrap();
    assert_eq!(
        work.charge(1, ChargedBytes::new(41)),
        Err(Error::ByteCeilingReached { ceiling: 100 })
    );
    assert_eq!(work.ledger().charged_bytes(), ChargedBytes::new(60));
    work.charge(1, ChargedBytes::new(40)).unwrap();
    assert_eq!(work.ledger().charged_bytes(), ChargedBytes::new(100));
}

#[test]
fn nested_operations_spend_from_the_same_budget() {
    let outer: Vec<u64> = (0..6).collect();
    for policy in policies() {
        let work = Work::new(
            policy,
            ExecutionBudget::new(Some(40), None),
            CancellationToken::never(),
        );
        let answer = work.map_ordered(&outer, |work, _| {
            let inner = [1u64, 2, 3, 4];
            let sums = work.map_ordered(&inner, |work, &units| {
                work.charge(units, ChargedBytes::ZERO)?;
                Ok::<_, Error>(units)
            })?;
            Ok::<_, Error>(sums.iter().sum::<u64>())
        });
        assert_eq!(
            answer,
            Err(Error::WorkCeilingReached { ceiling: 40 }),
            "{policy:?}"
        );
        assert_eq!(work.ledger().work_units(), 40, "four whole items of ten");
    }
}
