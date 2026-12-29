//! A nested scope's own ceilings stop only the scope: the request's token
//! and budget stay usable, and every policy answers alike.
use worth_exec::{issue_root_work, unbounded_budget};
use worth_exec::{CancellationSource, ChargedBytes, Error, ExecutionBudget, NestedBudgetStop};

use crate::policies;

fn units(work_units: u64) -> ExecutionBudget {
    crate::budget(Some(work_units), None)
}

#[test]
fn narrow_takes_the_tighter_ceiling_of_each_kind() {
    let request = crate::budget(Some(100), None);
    let scope = crate::budget(Some(400), Some(ChargedBytes::new(64)));
    let narrowed = request.narrow(scope);
    assert_eq!(narrowed.work_units(), Some(100));
    assert_eq!(narrowed.charged_bytes(), Some(ChargedBytes::new(64)));
    assert_eq!(
        unbounded_budget().narrow(unbounded_budget()),
        unbounded_budget()
    );
}

#[test]
fn an_exhausted_nested_scope_stops_locally_and_the_request_goes_on() {
    for policy in policies() {
        let source = CancellationSource::new();
        let work = issue_root_work(policy, units(100), source.token());
        let scoped = work.nested(units(10), |scope| {
            assert_eq!(scope.work_unit_ceiling(), Some(10));
            loop {
                scope.charge(4, ChargedBytes::ZERO)?;
            }
        });
        let stop = NestedBudgetStop::WorkCeilingReached { ceiling: 10 };
        assert_eq!(
            scoped,
            Err::<(), _>(Error::NestedBudgetExceeded(stop)),
            "{policy:?}"
        );
        assert!(!source.is_cancelled(), "the request's token is untouched");
        assert_eq!(work.check_stop(), Ok(()), "a nested stop is not latched");
        work.charge(50, ChargedBytes::ZERO)
            .expect("the request still has budget");
        assert_eq!(
            work.ledger().work_units(),
            58,
            "the scope spent two charges of four"
        );
    }
}

#[test]
fn a_request_ceiling_met_inside_a_nested_scope_refuses_as_the_requests() {
    let work = issue_root_work(policies()[0], units(20), CancellationSource::new().token());
    let scoped = work.nested(units(100), |scope| scope.charge(25, ChargedBytes::ZERO));
    assert_eq!(scoped, Err(Error::WorkCeilingReached { ceiling: 20 }));
    assert_eq!(work.ledger().work_units(), 0);
}

#[test]
fn an_inner_scope_is_bounded_by_what_its_outer_scope_left() {
    let work = issue_root_work(
        policies()[0],
        unbounded_budget(),
        CancellationSource::new().token(),
    );
    let outer = work.nested(units(30), |outer| {
        outer.charge(25, ChargedBytes::ZERO)?;
        outer.nested(units(100), |inner| inner.charge(10, ChargedBytes::ZERO))
    });
    let stop = NestedBudgetStop::WorkCeilingReached { ceiling: 30 };
    assert_eq!(
        outer,
        Err(Error::NestedBudgetExceeded(stop)),
        "the refusal names the scope's static ceiling, not what was left"
    );
    assert_eq!(work.ledger().work_units(), 25);
}

#[test]
fn a_nested_scope_inside_map_ordered_reads_the_same_ceilings_under_every_policy() {
    for policy in policies() {
        let work = issue_root_work(
            policy,
            unbounded_budget(),
            CancellationSource::new().token(),
        );
        let answer = work.nested(units(30), |outer| {
            outer.map_ordered(&[25, 0, 0], |piece, &cost| {
                piece.charge(cost, ChargedBytes::ZERO)?;
                piece.nested(units(100), |inner| Ok(inner.work_unit_ceiling()))
            })
        });
        assert_eq!(answer, Ok::<_, Error>(vec![Some(30); 3]), "{policy:?}");
        assert_eq!(work.ledger().work_units(), 25, "{policy:?}");
    }
}

#[test]
fn items_falling_back_from_exhausted_scopes_answer_as_serial() {
    let items: Vec<u64> = (0..40).map(|at| (at * 7) % 13).collect();
    let run = |policy| {
        let work = issue_root_work(policy, units(600), CancellationSource::new().token());
        let answer = work.map_ordered(&items, |work, &cost| {
            let precise = work.nested(units(8), |scope| {
                scope.charge(cost, ChargedBytes::ZERO)?;
                Ok::<_, Error>(cost * 10)
            });
            match precise {
                Err(Error::NestedBudgetExceeded(_)) => {
                    work.charge(1, ChargedBytes::ZERO).map(|()| 0)
                }
                other => other,
            }
        });
        (answer, work.ledger())
    };
    let serial = run(policies()[0]);
    assert!(
        serial.0.as_ref().is_ok_and(|mapped| mapped.contains(&0)),
        "some scopes ran out"
    );
    for policy in policies() {
        assert_eq!(run(policy), serial, "{policy:?}");
    }
}

#[test]
fn loans_distinguish_local_nested_and_request_limits() {
    use worth_exec::{Reading, Usage};
    for policy in policies() {
        let work = issue_root_work(policy, units(5), CancellationSource::new().token());
        let ask = |n| {
            Reading::of_meter(
                Usage {
                    units: 1,
                    ..Usage::default()
                },
                Usage {
                    units: n,
                    ..Usage::default()
                },
            )
            .unwrap()
        };
        let local = work.lend(|_| (ask(4), Err::<(), _>("local")));
        assert_eq!(local, Ok(Err("local")));
        assert!(!work.refused());
        let nested = work.nested(units(3), |scope| {
            scope.lend(|loan| {
                assert_eq!(loan.unit_ceiling(), Some(3));
                (ask(6), ())
            })
        });
        assert_eq!(
            nested,
            Err(Error::NestedBudgetExceeded(
                NestedBudgetStop::WorkCeilingReached { ceiling: 3 }
            ))
        );
        assert_eq!(work.exceeded(), None);
        assert!(work.refused());
        assert_eq!(
            work.lend(|_| (ask(4), ())),
            Err(Error::WorkCeilingReached { ceiling: 5 })
        );
        assert_eq!(work.ledger().work_units(), 3);
    }
}
