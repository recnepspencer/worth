use crate::{budget, policies};
use worth_exec::{
    issue_root_work, CancellationSource, ChargedBytes, Error, MeasuredCost, Reading, Usage, Work,
};

fn depth(work: &Work, levels: usize) -> Result<(), Error> {
    if levels == 0 {
        return work.charge(1, ChargedBytes::ZERO);
    }
    work.nested(budget(None, None), |child| depth(child, levels - 1))
}

#[test]
fn record_limits_discard_the_whole_optimization_without_losing_a_debit() {
    let stop = CancellationSource::new();
    let work = issue_root_work(policies()[0], budget(None, None), stop.token());
    for levels in [64, 65] {
        let (outcome, cost) = work.record_cost(|| depth(&work, levels));
        outcome.unwrap();
        assert_eq!(cost.is_some(), levels == 64);
        if let Some(cost) = cost {
            assert!(work.replay_cost(&cost).unwrap());
        }
    }
    let (_, cost) = work.record_cost(|| {
        for _ in 0..65537 {
            work.charge(1, ChargedBytes::ZERO).unwrap();
        }
    });
    assert!(cost.is_none());
    assert_eq!(work.ledger().work_units(), 65540);
    assert!(!work.refused());
}

#[test]
fn recovered_local_refusals_and_unwinds_cannot_supply_partial_records() {
    let stop = CancellationSource::new();
    let work = issue_root_work(policies()[0], budget(None, None), stop.token());
    let (_, cost) = work.record_cost(|| {
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            work.record_cost(|| {
                work.charge(2, ChargedBytes::ZERO).unwrap();
                std::panic::resume_unwind(Box::new(()))
            })
        }));
        assert!(caught.is_err());
    });
    assert!(cost.is_none());
    let (result, cost) = work.record_cost(|| {
        work.nested(budget(Some(1), None), |child| {
            let _refused = child.charge(3, ChargedBytes::ZERO);
            Ok::<_, Error>(())
        })
    });
    result.unwrap();
    assert!(cost.is_none());
    assert_eq!(work.ledger().work_units(), 2);
}

#[test]
fn replay_of_ordered_work_preserves_the_first_stop_and_prior_ledger() {
    for policy in policies() {
        let source = CancellationSource::new();
        let work = issue_root_work(policy, budget(None, None), source.token());
        let (_, cost) = work.record_cost(|| {
            work.map_ordered(&[3, 5], |piece, &n| piece.charge(n, ChargedBytes::new(4)))
                .unwrap()
        });
        let cost = cost.unwrap();
        let (_, again) = work.record_cost(|| assert!(work.replay_cost(&cost).unwrap()));
        let ledger = work.ledger();
        assert_eq!(
            (
                ledger.work_units(),
                ledger.span_units(),
                ledger.charged_bytes().get()
            ),
            (16, 10, 16)
        );
        source.time_out();
        source.cancel();
        assert_eq!(work.replay_cost(&again.unwrap()), Err(Error::TimedOut));
        assert_eq!(work.check_stop(), Err(Error::TimedOut));
        assert_eq!(work.ledger(), ledger);
    }
}

#[test]
fn direct_parent_debits_are_outside_a_nested_limit_on_replay() {
    let stop = CancellationSource::new();
    let work = issue_root_work(policies()[0], budget(Some(12), None), stop.token());
    let (result, cost) = work.record_cost(|| {
        work.nested(budget(Some(1), None), |scope| {
            work.charge(5, ChargedBytes::ZERO)?;
            scope.charge(1, ChargedBytes::ZERO)
        })
    });
    result.unwrap();
    assert!(work.replay_cost(&cost.unwrap()).unwrap());
    assert_eq!(work.ledger().work_units(), 12);
}

#[test]
fn cancellation_during_recording_keeps_only_the_reached_prefix_under_every_policy() {
    let mut expected = None;
    for policy in policies() {
        let source = CancellationSource::new();
        let mut work = issue_root_work(policy, budget(Some(20), None), source.token());
        work.narrow(budget(Some(10), None), CancellationSource::new().token())
            .unwrap();
        let (outcome, record) = work.record_cost(|| {
            work.map_ordered(&[3, 5], |piece, &n| piece.charge(n, ChargedBytes::new(4)))?;
            source.cancel();
            work.charge(2, ChargedBytes::ZERO)
        });
        assert!(record.is_none());
        assert_eq!(outcome, Err(Error::Cancelled));
        assert_eq!(work.ledger().work_units(), 8);
        assert_eq!(
            *expected.get_or_insert((outcome, work.ledger())),
            (outcome, work.ledger())
        );
    }
}

#[test]
fn measured_cost_preserves_span_and_refuses_a_short_balance() {
    for policy in policies() {
        let source = CancellationSource::new();
        let work = issue_root_work(
            policy,
            budget(Some(16), Some(ChargedBytes::new(15))),
            source.token(),
        );
        let (_, cost) = work
            .measure(|w| w.map_ordered(&[3, 5], |piece, &n| piece.charge(n, ChargedBytes::new(4))))
            .unwrap();
        let cost = cost.unwrap();
        let spent = cost.spent();
        assert_eq!(
            (
                spent.work_units(),
                spent.span_units(),
                spent.charged_bytes().get()
            ),
            (8, 5, 8)
        );
        let (_, record) = work.record_cost(|| {
            assert_eq!(
                work.charge_recorded(cost),
                Err(Error::ByteCeilingReached { ceiling: 15 })
            );
        });
        assert!(record.is_none());
        assert_eq!(work.ledger(), spent);
        assert_eq!(
            work.first_stop(),
            Some(Error::ByteCeilingReached { ceiling: 15 })
        );
    }
}

#[test]
fn a_measured_fallback_after_a_local_refusal_has_no_shareable_cost() {
    let source = CancellationSource::new();
    let work = issue_root_work(policies()[0], budget(None, None), source.token());
    let (value, cost) = work
        .measure(|w| {
            let refused = w.nested(budget(Some(1), None), |slot| {
                slot.charge(2, ChargedBytes::ZERO)
            });
            assert!(matches!(refused, Err(Error::NestedBudgetExceeded(_))));
            Ok::<_, Error>(42)
        })
        .unwrap();
    assert_eq!(value, 42);
    assert!(cost.is_none());
}

fn usage(units: u64, bytes: u64) -> Usage {
    Usage {
        units,
        bytes: ChargedBytes::new(bytes),
    }
}

#[test]
fn a_recorded_cost_rejects_an_impossible_span_or_either_understated_peak() {
    for (span, peak) in [(9, usage(8, 5)), (8, usage(7, 5)), (8, usage(8, 4))] {
        assert_eq!(
            MeasuredCost::from_recorded(usage(8, 5), span, peak),
            Err(Error::InvalidReading)
        );
    }
}

#[test]
fn a_measured_piece_remembers_independent_peaks_above_the_spent_prefix() {
    for policy in policies() {
        let source = CancellationSource::new();
        let issue = |units, bytes| {
            issue_root_work(
                policy,
                budget(Some(units), Some(ChargedBytes::new(bytes))),
                source.token(),
            )
        };
        let original = issue(15, 25);
        let (_, cost) = original
            .measure(|piece| {
                piece.charge(2, ChargedBytes::new(3))?;
                for (spent, peak) in [(usage(4, 2), usage(13, 4)), (usage(1, 2), usage(3, 20))] {
                    let reading = Reading::of_meter(spent, peak)?;
                    piece.lend(|_| (reading, ()))?;
                }
                Ok::<_, Error>(())
            })
            .unwrap();
        let cost = cost.unwrap();
        assert_eq!(
            cost,
            MeasuredCost::from_recorded(usage(7, 7), 7, usage(15, 25)).unwrap()
        );
        for (units, bytes, expected) in [
            (14, 25, Err(Error::WorkCeilingReached { ceiling: 14 })),
            (15, 24, Err(Error::ByteCeilingReached { ceiling: 24 })),
            (15, 25, Ok(())),
        ] {
            let work = issue(units, bytes);
            assert_eq!(work.charge_recorded(cost), expected);
            assert_eq!(work.ledger(), original.ledger());
            assert_eq!(work.first_stop(), expected.err());
        }
    }
}
