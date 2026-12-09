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

#[test]
fn every_piece_reads_the_request_budget_whatever_earlier_pieces_spent() {
    for policy in policies() {
        let work = Work::new(
            policy,
            ExecutionBudget::new(Some(100), None),
            CancellationToken::never(),
        );
        let seen = work.map_ordered(&[10u64; 4], |work, &units| {
            work.charge(units, ChargedBytes::ZERO)?;
            Ok::<_, Error>(work.budget().work_units())
        });
        assert_eq!(seen, Ok(vec![Some(100); 4]), "{policy:?}");
        let joined = work.fork_join(
            |work| {
                work.charge(5, ChargedBytes::ZERO)?;
                Ok::<_, Error>(work.budget().work_units())
            },
            |work| Ok(work.budget().work_units()),
        );
        assert_eq!(joined, Ok((Some(100), Some(100))), "{policy:?}");
    }
}

#[test]
fn a_charge_whose_exact_sum_passes_u64_max_passes_a_u64_max_ceiling() {
    let ceilings = ExecutionBudget::new(Some(u64::MAX), Some(ChargedBytes::new(u64::MAX)));
    let work = Work::new(policies()[0], ceilings, CancellationToken::never());
    work.charge(u64::MAX - 1, ChargedBytes::new(u64::MAX - 1))
        .unwrap();
    assert_eq!(
        work.charge(2, ChargedBytes::ZERO),
        Err(Error::WorkCeilingReached { ceiling: u64::MAX }),
        "the exact sum passes the ceiling even where a u64 sum would saturate"
    );
    assert_eq!(
        work.charge(0, ChargedBytes::new(2)),
        Err(Error::ByteCeilingReached { ceiling: u64::MAX })
    );
    assert_eq!(work.ledger().work_units(), u64::MAX - 1);
    assert_eq!(
        work.ledger().charged_bytes(),
        ChargedBytes::new(u64::MAX - 1)
    );
    work.charge(1, ChargedBytes::new(1)).unwrap();
    assert_eq!(work.ledger().work_units(), u64::MAX);
}
