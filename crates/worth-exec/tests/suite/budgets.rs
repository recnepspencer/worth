//! Ceilings refuse at the same item, with the same ledger, under every policy.
use worth_exec::{issue_root_work, scratch_work, uncancellable_token};
use worth_exec::{CancellationSource, ChargedBytes, Error, Work};

use crate::policies;

#[test]
fn a_work_ceiling_refuses_the_item_that_crosses_it() {
    let items: Vec<u64> = vec![10; 50];
    for policy in policies() {
        let work = issue_root_work(policy, crate::budget(Some(95), None), uncancellable_token());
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
    let budget = crate::budget(None, Some(ChargedBytes::new(100)));
    let work = issue_root_work(policies()[0], budget, uncancellable_token());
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
        let work = issue_root_work(policy, crate::budget(Some(40), None), uncancellable_token());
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
        let work = issue_root_work(
            policy,
            crate::budget(Some(100), None),
            uncancellable_token(),
        );
        let seen = work.map_ordered(&[10u64; 4], |work, &units| {
            work.charge(units, ChargedBytes::ZERO)?;
            Ok::<_, Error>(work.work_unit_ceiling())
        });
        assert_eq!(seen, Ok(vec![Some(100); 4]), "{policy:?}");
    }
}

#[test]
fn a_charge_whose_exact_sum_passes_u64_max_passes_a_u64_max_ceiling() {
    let ceilings = crate::budget(Some(u64::MAX), Some(ChargedBytes::new(u64::MAX)));
    let work = issue_root_work(policies()[0], ceilings, uncancellable_token());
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

#[test]
fn scratch_work_shares_the_ceilings_and_the_cancellation_but_not_the_spending() {
    let source = CancellationSource::new();
    let parent = issue_root_work(
        policies()[1],
        crate::budget(Some(100), None),
        source.token(),
    );
    parent.charge(60, ChargedBytes::ZERO).unwrap();
    let scratch = scratch_work(&parent);
    scratch.charge(90, ChargedBytes::ZERO).unwrap();
    assert_eq!(
        scratch.charge(20, ChargedBytes::ZERO),
        Err(Error::WorkCeilingReached { ceiling: 100 })
    );
    drop(scratch);
    assert_eq!(parent.ledger().work_units(), 60);
    parent.charge(40, ChargedBytes::ZERO).unwrap();
    let scratch = scratch_work(&parent);
    source.cancel();
    assert_eq!(scratch.checkpoint(), Err(Error::Cancelled));
}

#[test]
fn a_request_counts_what_any_piece_of_it_refused_and_nothing_else() {
    for policy in policies() {
        let source = CancellationSource::new();
        let work = issue_root_work(policy, crate::budget(Some(100), None), source.token());
        let refusals = work.refusals();
        let hidden = |work: &Work, units| {
            let _hidden = work.charge(units, ChargedBytes::ZERO);
        };
        hidden(&work, 10);
        assert_eq!(refusals.seen(), 0);
        let pieces = work.map_ordered(&[101u64, 1], |piece, &units| {
            hidden(piece, units);
            Ok::<_, Error>(())
        });
        pieces.unwrap();
        let charged = refusals.seen();
        assert!(charged > 0, "{policy:?}");
        hidden(&scratch_work(&work), 101);
        assert_eq!(refusals.seen(), charged, "scratch work is its own");
        source.cancel();
        hidden(&work, 0);
        assert_eq!(refusals.seen(), charged + 1);
    }
}

#[test]
fn a_discarded_attempt_reports_no_refusal_to_its_parent() {
    use std::sync::atomic::{AtomicBool, Ordering};

    for observe_before in [false, true] {
        let work = issue_root_work(
            policies()[1],
            crate::budget(Some(5), None),
            uncancellable_token(),
        );
        let observed = observe_before.then(|| work.refusals());
        let stale = AtomicBool::new(true);
        work.map_ordered_checked(
            &[0, 1],
            |piece, &item| {
                if item == 0 && stale.load(Ordering::SeqCst) {
                    assert!(piece.charge(6, ChargedBytes::ZERO).is_err());
                }
                Ok::<_, Error>(())
            },
            |&item| item != 0 || !stale.swap(false, Ordering::SeqCst),
        )
        .unwrap();
        assert!(!stale.into_inner());
        let observed = observed.unwrap_or_else(|| work.refusals());
        assert_eq!((observed.seen(), observed.stop()), (0, None));
        assert_eq!(work.exceeded(), None);
    }
}

#[test]
fn a_loan_debits_the_prefix_once_even_when_the_piece_fails_or_hides_a_denial() {
    use worth_exec::{Reading, Usage};
    let usage = |units, bytes| Usage {
        units,
        bytes: ChargedBytes::new(bytes),
    };
    for asked in [usage(1, 2), usage(2, 1)] {
        assert!(matches!(
            Reading::of_meter(usage(2, 2), asked),
            Err(Error::InvalidReading)
        ));
    }
    for policy in policies() {
        let work = issue_root_work(
            policy,
            crate::budget(Some(5), Some(ChargedBytes::new(8))),
            uncancellable_token(),
        );
        let failure = work.lend(|_| {
            (
                Reading::of_meter(usage(2, 1), usage(2, 1)).unwrap(),
                Err::<(), _>("domain"),
            )
        });
        assert_eq!(failure, Ok(Err("domain")));
        let over = work.lend(|loan| {
            assert_eq!(loan.unit_ceiling(), Some(3));
            assert_eq!(loan.byte_ceiling(), Some(ChargedBytes::new(7)));
            (Reading::of_meter(usage(1, 2), usage(4, 2)).unwrap(), 42)
        });
        assert_eq!(over, Err(Error::WorkCeilingReached { ceiling: 5 }));
        assert_eq!(work.ledger().work_units(), 3);
        assert_eq!(work.ledger().span_units(), 3);
        assert_eq!(work.ledger().charged_bytes().get(), 3);
        assert_eq!(work.refusals().seen(), 1);
        work.lend(|_| (Reading::of_meter(usage(2, 5), usage(2, 5)).unwrap(), ()))
            .unwrap();
        work.lend(|loan| {
            assert_eq!(loan.unit_ceiling(), Some(0));
            assert_eq!(loan.byte_ceiling(), Some(ChargedBytes::ZERO));
            (
                Reading::of_meter(Usage::default(), Usage::default()).unwrap(),
                (),
            )
        })
        .unwrap();
    }
}
