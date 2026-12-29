//! Request stops are execution stops, never domain refusals: the first one
//! wins, and a callback that swallows one cannot answer past it.
use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token};
use worth_exec::{CancellationSource, ChargedBytes, Error, ExecutionStop, NestedBudgetStop, Work};

use crate::{policies, Failure};

#[test]
fn every_refusal_names_the_execution_stop_it_is() {
    let nested = NestedBudgetStop::WorkCeilingReached { ceiling: 3 };
    let table = [
        (Error::InvalidReading, ExecutionStop::BudgetExceeded),
        (
            Error::WorkerPanicked { index: 2 },
            ExecutionStop::WorkerPanicked,
        ),
        (Error::Cancelled, ExecutionStop::Cancelled),
        (Error::TimedOut, ExecutionStop::TimedOut),
        (
            Error::WorkCeilingReached { ceiling: 1 },
            ExecutionStop::BudgetExceeded,
        ),
        (
            Error::ByteCeilingReached { ceiling: 1 },
            ExecutionStop::BudgetExceeded,
        ),
        (
            Error::NestedBudgetExceeded(nested),
            ExecutionStop::NestedBudgetExceeded,
        ),
    ];
    for (error, stop) in table {
        assert_eq!(error.stop(), stop, "{error}");
    }
}

#[test]
fn a_timed_out_request_answers_timed_out_and_a_later_cancel_does_not_replace_it() {
    let source = CancellationSource::new();
    source.time_out();
    source.cancel();
    for policy in policies() {
        let work = issue_root_work(policy, unbounded_budget(), source.token());
        let answer = work.map_ordered(&[1, 2, 3], |_, &item| Ok::<_, Error>(item));
        assert_eq!(answer, Err(Error::TimedOut), "{policy:?}");
        assert_eq!(work.charge(1, ChargedBytes::ZERO), Err(Error::TimedOut));
    }
}

#[test]
fn a_callback_that_swallows_a_cancel_cannot_return_its_partial_result() {
    for policy in policies() {
        let source = CancellationSource::new();
        let work = issue_root_work(policy, unbounded_budget(), source.token());
        let answer = work.map_ordered(&[0usize, 1, 2], |work, &item| {
            if item == 2 {
                source.cancel();
                // The callback ignores the stop and returns what it has.
                let _ignored = work.checkpoint();
            }
            Ok::<_, Error>(item)
        });
        assert_eq!(answer, Err(Error::Cancelled), "{policy:?}");
        assert_eq!(work.check_stop(), Err(Error::Cancelled));
    }
}

#[test]
fn a_swallowed_cancel_outranks_the_callbacks_own_domain_refusal() {
    for policy in policies() {
        let source = CancellationSource::new();
        let work = issue_root_work(policy, unbounded_budget(), source.token());
        let answer: Result<Vec<usize>, Failure> = work.map_ordered(&[()], |work, _| {
            source.cancel();
            let _ignored = work.charge(1, ChargedBytes::ZERO);
            Err(Failure::Item(1))
        });
        assert_eq!(answer, Err(Failure::Work(Error::Cancelled)), "{policy:?}");
    }
}

#[test]
fn only_a_stop_observed_during_staging_outranks_the_stage_refusal() {
    for policy in policies() {
        for stop in [Error::Cancelled, Error::TimedOut] {
            for observe in [true, false] {
                let source = CancellationSource::new();
                let work = issue_root_work(policy, unbounded_budget(), source.token());
                let answer = work.speculate_ordered_waves(
                    &(),
                    &[()],
                    |_, _| true,
                    |child, _, _| {
                        child.charge(3, ChargedBytes::ZERO)?;
                        Ok(((), ()))
                    },
                    |_, _| false,
                    |_, _, _| {
                        if stop == Error::TimedOut {
                            source.time_out();
                        } else {
                            source.cancel();
                        }
                        if observe {
                            let _ignored = work.checkpoint();
                        }
                        Err::<(), _>(Failure::Item(1))
                    },
                );
                let expected = if observe {
                    Failure::Work(stop)
                } else {
                    Failure::Item(1)
                };
                assert_eq!(answer, Err(expected), "{policy:?}, observe={observe}");
                assert_eq!(work.ledger().work_units(), 3);
            }
        }
    }
}

#[test]
fn check_stop_answers_a_stop_a_hosts_own_callback_observed() {
    let source = CancellationSource::new();
    let work = issue_root_work(policies()[0], unbounded_budget(), source.token());
    assert_eq!(work.check_stop(), Ok(()));
    let host_callback = |work: &Work| {
        source.time_out();
        work.checkpoint().is_err()
    };
    assert!(
        host_callback(&work),
        "the callback saw the stop and went on"
    );
    assert_eq!(work.check_stop(), Err(Error::TimedOut));
}

#[test]
fn exceeded_reports_a_swallowed_request_ceiling_refusal_under_every_policy() {
    for policy in policies() {
        let work = issue_root_work(policy, crate::budget(Some(5), None), uncancellable_token());
        assert_eq!(work.exceeded(), None);
        let answer = work.map_ordered(&[3u64, 3, 1], |piece, &units| {
            // The callback falls back to a free answer when refused.
            Ok::<_, Error>(piece.charge(units, ChargedBytes::ZERO).is_ok())
        });
        assert_eq!(answer, Ok(vec![true, false, true]), "{policy:?}");
        assert_eq!(work.ledger().work_units(), 4);
        assert_eq!(
            work.exceeded(),
            Some(Error::WorkCeilingReached { ceiling: 5 }),
            "{policy:?}"
        );
    }
}

#[test]
fn exceeded_ignores_a_nested_scope_refusal_the_request_survives() {
    for policy in policies() {
        let work = issue_root_work(policy, crate::budget(Some(50), None), uncancellable_token());
        let inner = work.nested(crate::budget(Some(2), None), |piece| {
            piece.charge(3, ChargedBytes::ZERO)
        });
        assert_eq!(
            inner.map_err(|e| e.stop()),
            Err(ExecutionStop::NestedBudgetExceeded)
        );
        work.charge(10, ChargedBytes::ZERO).unwrap();
        assert_eq!(work.exceeded(), None, "{policy:?}");
        assert!(work.refused(), "{policy:?}: the scope's refusal is told");
    }
}
