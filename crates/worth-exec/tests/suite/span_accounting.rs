//! The ledger keeps total work and the critical-path span, both fixed by the
//! structure of the operations, so a serial run on one core reports the
//! span a wide run would have.
use worth_exec::{CancellationToken, ChargedBytes, Error, ExecutionBudget, Work};

use crate::policies;

fn work(policy: worth_exec::ExecutionRequestPolicy) -> Work {
    Work::new(
        policy,
        ExecutionBudget::UNLIMITED,
        CancellationToken::never(),
    )
}

#[test]
fn sequential_charges_add_to_both_work_and_span() {
    let work = work(policies()[0]);
    for units in [3, 4, 5] {
        work.charge(units, ChargedBytes::ZERO).unwrap();
    }
    assert_eq!(
        (work.ledger().work_units(), work.ledger().span_units()),
        (12, 12)
    );
}

#[test]
fn a_wide_map_spans_only_its_longest_item() {
    let items: Vec<u64> = (1..=1_000).map(|at| at % 17 + 1).collect();
    for policy in policies() {
        let work = work(policy);
        work.map_ordered(&items, |work, &units| {
            work.charge(units, ChargedBytes::ZERO)
        })
        .unwrap();
        let ledger = work.ledger();
        assert_eq!(ledger.work_units(), items.iter().sum::<u64>(), "{policy:?}");
        assert_eq!(ledger.span_units(), 17, "{policy:?}");
    }
}

#[test]
fn a_reduce_of_1024_items_spans_ten_levels() {
    for policy in policies() {
        let work = work(policy);
        let total = work.reduce((0..1_024u64).collect(), |work, left, right| {
            work.charge(1, ChargedBytes::ZERO)?;
            Ok::<_, Error>(left + right)
        });
        assert_eq!(total, Ok(Some(1_023 * 1_024 / 2)));
        assert_eq!(
            (work.ledger().work_units(), work.ledger().span_units()),
            (1_023, 10)
        );
    }
}

#[test]
fn a_fork_spans_its_longer_side_after_what_preceded_it() {
    for policy in policies() {
        let work = work(policy);
        work.charge(5, ChargedBytes::ZERO).unwrap();
        work.fork_join(
            |work| work.charge(3, ChargedBytes::ZERO),
            |work| work.charge(7, ChargedBytes::ZERO),
        )
        .unwrap();
        assert_eq!(
            (work.ledger().work_units(), work.ledger().span_units()),
            (15, 12)
        );
    }
}
