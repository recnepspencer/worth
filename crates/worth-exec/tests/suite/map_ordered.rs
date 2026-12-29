//! `map_ordered` answers what a serial run answers, under every policy.
use std::sync::atomic::{AtomicUsize, Ordering};

use proptest::prelude::*;
use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token};
use worth_exec::{ChargedBytes, Error};

use crate::{policies, Failure};

fn bits(value: f64) -> u64 {
    value.to_bits()
}

#[test]
fn floating_point_results_are_bit_identical_serial_and_automatic() {
    let items: Vec<f64> = (0..2_000).map(|at| f64::from(at) * 0.731).collect();
    let run = |policy| {
        let work = issue_root_work(policy, unbounded_budget(), uncancellable_token());
        let mapped = work
            .map_ordered(&items, |work, &x| {
                work.charge(1, ChargedBytes::new(8))?;
                Ok::<_, Error>((0..50).fold(x, |acc, step| (acc.sin() + f64::from(step)).sqrt()))
            })
            .unwrap();
        (
            mapped.into_iter().map(bits).collect::<Vec<_>>(),
            work.ledger(),
        )
    };
    let serial = run(policies()[0]);
    assert_eq!(serial.1.work_units(), 2_000);
    assert_eq!(serial.1.charged_bytes(), ChargedBytes::new(16_000));
    for policy in policies() {
        assert_eq!(run(policy), serial, "{policy:?}");
    }
}

#[test]
fn the_first_failing_item_in_order_decides_the_error() {
    let items: Vec<usize> = (0..64).collect();
    for policy in policies() {
        let work = issue_root_work(policy, unbounded_budget(), uncancellable_token());
        let answer = work.map_ordered(&items, |work, &item| {
            work.charge(1, ChargedBytes::ZERO)?;
            if item == 41 || item == 17 {
                return Err(Failure::Item(item));
            }
            Ok(item)
        });
        assert_eq!(answer, Err(Failure::Item(17)), "{policy:?}");
        assert_eq!(
            work.ledger().work_units(),
            18,
            "only items up to the failure count"
        );
    }
}

#[test]
fn a_run_ahead_that_does_not_stand_runs_again_and_counts_once() {
    let items: Vec<usize> = (0..8).collect();
    for policy in policies() {
        let work = issue_root_work(policy, unbounded_budget(), uncancellable_token());
        let runs: Vec<_> = items.iter().map(|_| AtomicUsize::new(0)).collect();
        let mut asked = Vec::new();
        let answer = work.map_ordered_checked(
            &items,
            |work, &item| {
                work.charge(1, ChargedBytes::ZERO)?;
                Ok::<_, Error>(runs[item].fetch_add(1, Ordering::SeqCst))
            },
            |&item| {
                asked.push(item);
                !item.is_multiple_of(3)
            },
        );
        assert_eq!(work.ledger().work_units(), 8, "{policy:?}");
        // Nothing runs ahead of a serial map, or of one without a helper.
        if !asked.is_empty() {
            assert_eq!(asked, items, "{policy:?}: every item, in order");
        }
        let again = |item: &usize| usize::from(!asked.is_empty() && item.is_multiple_of(3));
        assert_eq!(answer, Ok(items.iter().map(again).collect()), "{policy:?}");
    }
}

#[test]
fn an_empty_map_spends_nothing() {
    for policy in policies() {
        let work = issue_root_work(policy, unbounded_budget(), uncancellable_token());
        let mapped = work.map_ordered(&[] as &[u8], |_, &item| Ok::<_, Error>(item));
        assert_eq!(mapped, Ok(Vec::new()));
        assert_eq!(work.ledger().work_units(), 0);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]
    #[test]
    fn every_policy_matches_serial_results_errors_and_ledger(
        items in prop::collection::vec((0u64..20, 0u64..64, any::<bool>(), 0u8..16), 0..48),
        work_ceiling in prop::option::of(1u64..400),
        byte_ceiling in prop::option::of(1u64..1_200),
    ) {
        let budget = crate::budget(work_ceiling, byte_ceiling.map(ChargedBytes::new));
        let run = |policy| {
            let work = issue_root_work(policy, budget, uncancellable_token());
            let answer = work.map_ordered(&items, |work, &(units, bytes, swallow, fails)| {
                // Some items carry on with a cheaper path when a charge is refused.
                match work.charge(units, ChargedBytes::new(bytes)) {
                    Err(_) if swallow => return Ok(u64::MAX),
                    refused => refused?,
                }
                if fails == 0 {
                    return Err(Failure::Item(usize::from(fails)));
                }
                Ok(units * 31 + bytes)
            });
            (answer, work.ledger())
        };
        let serial = run(policies()[0]);
        for policy in policies() {
            prop_assert_eq!(run(policy), serial.clone(), "{:?}", policy);
        }
    }
}

#[test]
fn nested_loans_carry_unspent_demand_into_the_serial_reuse_check() {
    use worth_exec::{Reading, Usage};
    for policy in policies() {
        let budget = crate::budget(Some(6), None);
        let work = issue_root_work(policy, budget, uncancellable_token());
        let results = work
            .map_ordered(&[2, 1], |piece, &units| {
                piece.charge(units, ChargedBytes::ZERO)?;
                if units == 2 {
                    return Ok::<_, Error>(true);
                }
                // Locally declined with no debit. Four would fit in the original
                // speculative lane but not after the preceding item and charge.
                let answer = piece.nested(budget, |scope| {
                    scope.lend(|_| {
                        (
                            Reading::of_meter(
                                Usage::default(),
                                Usage {
                                    units: 4,
                                    ..Usage::default()
                                },
                            )
                            .unwrap(),
                            true,
                        )
                    })
                });
                Ok(answer.is_ok())
            })
            .unwrap();
        assert_eq!(results, [true, false]);
        assert_eq!(work.ledger().work_units(), 3);
        assert_eq!(
            work.exceeded(),
            Some(Error::WorkCeilingReached { ceiling: 6 })
        );
    }
}
