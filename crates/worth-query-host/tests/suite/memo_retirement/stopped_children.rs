//! A parent that handles its child's refusal still cannot answer once the
//! request itself stopped: every enclosing demand refuses with the stop,
//! typed or not, and none of them is kept. A nested scope's stop is its own.

use worth_query_host::{ChargedBytes, Demanded, ExecutionStop, JobContext, Stop};

use super::*;
use crate::suite::fixture::budget;
use crate::suite::lean_vectors::{definition, numbers};

const CHILD: i64 = 3;

fn whole(key: &'static [u8]) -> Reading<'static> {
    Reading::whole_tables(key)
}

/// A weight quoted by a parent and again by its own parent, each of which
/// answers 0 when the demand below it refuses.
fn quoted_by<W: WorthProducer<Output = i64>>(
    ctx: &JobContext<'_, Press>,
    weigh: impl Fn() -> Result<i64, Error>,
) -> Result<i64, Demanded<W::Refusal>>
where
    Press: Declares<Producer, W>,
{
    ctx.produce::<W>(whole(b"outer"), |outer, _| {
        let inner = outer.produce::<W>(whole(b"parent"), |parent, _| {
            let weight = parent.produce::<Weigh>(whole(b"child"), |_, _| Ok(weigh()?));
            Ok(weight.unwrap_or(0))
        });
        Ok(inner.unwrap_or(0))
    })
}

/// The same by parents that declare a refusal, or by ones that do not.
fn quoted(
    ctx: &JobContext<'_, Press>,
    typed: bool,
    weigh: impl Fn() -> Result<i64, Error>,
) -> Result<i64, Error> {
    match typed {
        true => quoted_by::<Appraise>(ctx, weigh).map_err(|ended| match ended {
            Demanded::Refused(refusal) => panic!("nobody declined: {refusal}"),
            Demanded::Stopped(stop) => Error::DemandStopped(stop),
            Demanded::Host(error) => error,
        }),
        false => Ok(quoted_by::<Quote>(ctx, weigh)?),
    }
}

fn press() -> (Home<Press>, Session<Press>) {
    let home: Home<Press> = open(&RamDisk::new(), config());
    let presser = session(&home);
    plates(&presser, 1);
    (home, presser)
}

/// What an unhurried request then answers, and that it had to work it out.
fn afterwards(presser: &Session<Press>, typed: bool) {
    let runs = std::cell::Cell::new(0);
    let job = presser
        .compute_job(
            budget(1_000, 1 << 20),
            worth_query_host::CancellationSource::new().token(),
        )
        .unwrap();
    let weigh = || {
        runs.set(runs.get() + 1);
        Ok(CHILD)
    };
    let answer = job.run(|ctx| quoted(ctx, typed, weigh)).unwrap().0;
    assert_eq!((answer, runs.get()), (CHILD, 1), "typed: {typed}");
}

#[test]
fn a_childs_budget_stop_ends_every_demand_that_handles_it() {
    for typed in [false, true] {
        let (home, presser) = press();
        let job = presser
            .compute_job(
                budget(5, 1 << 20),
                worth_query_host::CancellationSource::new().token(),
            )
            .unwrap();
        let mut answer = None;
        let run = job.run(|ctx| {
            answer = Some(quoted(ctx, typed, || ctx.charge(6, 0).map(|()| CHILD)));
            Ok(())
        });
        let stop = Some(Stop::Execution(ExecutionStop::BudgetExceeded));
        assert_eq!(
            answer.unwrap().unwrap_err().interruption(),
            stop,
            "typed: {typed}"
        );
        assert_eq!(run.unwrap_err().interruption(), stop);
        assert_eq!(home.memo_stats().unwrap().resident, 0);
        afterwards(&presser, typed);
    }
}

#[test]
fn a_childs_cancel_ends_every_demand_that_handles_it() {
    for typed in [false, true] {
        let (home, presser) = press();
        let cancel = worth_query_host::CancellationSource::new();
        let job = presser
            .compute_job(budget(1_000, 1 << 20), cancel.token())
            .unwrap();
        let mut answer = None;
        let run = job.run(|ctx| {
            answer = Some(quoted(ctx, typed, || {
                cancel.cancel();
                ctx.charge(0, 0).map(|()| CHILD)
            }));
            Ok(())
        });
        let stop = Some(Stop::Execution(ExecutionStop::Cancelled));
        assert_eq!(
            answer.unwrap().unwrap_err().interruption(),
            stop,
            "typed: {typed}"
        );
        assert_eq!(run.unwrap_err().interruption(), stop);
        assert_eq!(home.memo_stats().unwrap().resident, 0);
        afterwards(&presser, typed);
    }
}

#[test]
fn a_nested_scopes_stop_in_a_child_leaves_an_untyped_parent_its_fallback() {
    let (home, presser) = press();
    let job = presser
        .compute_job(
            budget(1_000, 1 << 20),
            worth_query_host::CancellationSource::new().token(),
        )
        .unwrap();
    let over = |ctx: &JobContext<'_, Press>| {
        ctx.work().nested(budget(5, 64), |scope| {
            scope.charge(6, ChargedBytes::ZERO)?;
            Ok::<_, Error>(CHILD)
        })
    };
    let answer = job.run(|ctx| quoted(ctx, false, || over(ctx)));
    assert_eq!(answer.unwrap().0, 0, "the request goes on with a fallback");
    // Another request may ask with a wider scope.
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    afterwards(&presser, false);
}

/// A child that hides its own refused charge has only part of an answer.
/// Another request with the budget for it must work it out again.
#[test]
fn no_demand_around_a_child_that_hides_its_own_stop_is_kept() {
    hidden_stop(false);
}

#[test]
fn a_nested_callback_cannot_hide_a_stop_on_the_outer_work() {
    hidden_stop(true);
}

fn hidden_stop(nested: bool) {
    for typed in [false, true] {
        for cancels in [false, true] {
            let (home, presser) = press();
            let cancel = worth_query_host::CancellationSource::new();
            let job = presser
                .compute_job(budget(5, 1 << 20), cancel.token())
                .unwrap();
            let mut immediate = None;
            let run = job.run(|ctx| {
                let answer = quoted(ctx, typed, || {
                    let charge_outer = || {
                        if cancels {
                            cancel.cancel();
                        }
                        drop(ctx.charge(6, 0));
                        Ok(CHILD + 1)
                    };
                    if nested {
                        ctx.work().nested(budget(1, 64), |_| charge_outer())
                    } else {
                        charge_outer()
                    }
                });
                immediate = answer.as_ref().err().and_then(Error::interruption);
                answer
            });
            let stop = match cancels {
                true => Some(Stop::Execution(ExecutionStop::Cancelled)),
                false => Some(Stop::Execution(ExecutionStop::BudgetExceeded)),
            };
            assert_eq!(immediate, stop);
            assert_eq!(run.unwrap_err().interruption(), stop);
            assert_eq!(home.memo_stats().unwrap().resident, 0, "typed: {typed}");
            afterwards(&presser, typed);
        }
    }
}

/// The model of `StoppedAttempt.lean` proves how a job ends (0 an answer, 1 a
/// local refusal, 2 the request's stop) and how many of its three demands
/// are kept, by what the innermost child met.
#[test]
fn a_childs_refusal_replays_the_proved_memo_vector() {
    #[derive(Clone, Copy)]
    enum Meets {
        Nothing,
        Budget,
        Cancel,
        NestedScope,
        HiddenBudget,
    }
    let lean =
        include_str!("../../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean");
    let mut observed = Vec::new();
    for typed in [false, true] {
        for meets in [
            Meets::Nothing,
            Meets::Budget,
            Meets::Cancel,
            Meets::NestedScope,
            Meets::HiddenBudget,
        ] {
            let (home, presser) = press();
            let units = match meets {
                Meets::Budget | Meets::HiddenBudget => 5,
                Meets::Nothing | Meets::Cancel | Meets::NestedScope => 1_000,
            };
            let cancel = worth_query_host::CancellationSource::new();
            let job = presser
                .compute_job(budget(units, 1 << 20), cancel.token())
                .unwrap();
            let weigh = |ctx: &JobContext<'_, Press>| match meets {
                Meets::Nothing | Meets::Budget => ctx.charge(6, 0).map(|()| CHILD),
                Meets::Cancel => {
                    cancel.cancel();
                    ctx.charge(6, 0).map(|()| CHILD)
                }
                Meets::NestedScope => ctx.work().nested(budget(5, 64), |scope| {
                    scope.charge(6, ChargedBytes::ZERO)?;
                    Ok(CHILD)
                }),
                Meets::HiddenBudget => {
                    drop(ctx.charge(6, 0));
                    Ok(CHILD)
                }
            };
            let ended = job.run(|ctx| quoted(ctx, typed, || weigh(ctx)));
            observed.push(match ended.map_err(|refused| refused.interruption()) {
                Ok(_) => 0,
                Err(Some(Stop::Execution(ExecutionStop::NestedBudgetExceeded))) => 1,
                Err(Some(_)) => 2,
                Err(None) => panic!("the child refused for no stop"),
            });
            observed.push(home.memo_stats().unwrap().resident as u64);
        }
    }
    assert_eq!(observed, numbers(definition(lean, "memoVector")));
}

#[test]
fn a_siblings_nested_refusal_leaves_the_grandchild_cached() {
    let policy = worth_query_host::ExecutionRequestPolicy::Automatic(2.try_into().unwrap());
    let home: Home<Press> = open(&RamDisk::new(), config().workers(policy));
    let presser = session(&home);
    plates(&presser, 1);
    let job = presser
        .compute_job(
            budget(5, 1 << 20),
            worth_query_host::CancellationSource::new().token(),
        )
        .unwrap();
    let sync = std::sync::Barrier::new(2);
    let first = std::sync::atomic::AtomicBool::new(true);
    let result = job.run(|ctx| {
        Ok(ctx.produce::<Quote>(whole(b"parent"), |parent, _| {
            let answers = parent.produce_ordered::<Quote, _>(
                ctx.work(),
                &[b"A", b"B"],
                |key| whole(*key),
                |child, piece, key| {
                    if *key == b"A" {
                        let demand = || {
                            child.produce::<Weigh>(whole(b"grandchild"), |_, _| {
                                piece.charge(3, ChargedBytes::ZERO)?;
                                sync.wait();
                                sync.wait();
                                Ok(CHILD)
                            })
                        };
                        demand()?;
                        return demand();
                    }
                    // Only the speculative run overlaps A. B's nested
                    // refusal forces a serial replay after A has finished.
                    let overlap = first.swap(false, std::sync::atomic::Ordering::SeqCst);
                    if overlap {
                        sync.wait();
                    }
                    let local: Result<(), Error> = piece.nested(budget(1, 64), |scope| {
                        scope.charge(2, ChargedBytes::ZERO)?;
                        Ok(())
                    });
                    if overlap {
                        sync.wait();
                    }
                    assert_eq!(
                        local.unwrap_err().interruption(),
                        Some(Stop::Execution(ExecutionStop::NestedBudgetExceeded))
                    );
                    Ok(0)
                },
            )?;
            Ok(answers.into_iter().sum())
        })?)
    });
    assert_eq!(result.unwrap().1.work_units(), 3);
}

#[test]
fn competing_job_stops_keep_the_first() {
    let lean =
        include_str!("../../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean");
    let mut observed = Vec::new();
    for cancel_first in [false, true] {
        let (_home, presser) = press();
        let cancel = worth_query_host::CancellationSource::new();
        let job = presser
            .compute_job(budget(5, 1 << 20), cancel.token())
            .unwrap();
        let result = job.run(|ctx| {
            if cancel_first {
                cancel.cancel();
            }
            drop(ctx.charge(6, 0));
            cancel.cancel();
            drop(ctx.charge(6, 0));
            Ok(())
        });
        observed.push(match result.unwrap_err().interruption() {
            Some(Stop::Execution(ExecutionStop::BudgetExceeded)) => 1,
            Some(Stop::Execution(ExecutionStop::Cancelled)) => 2,
            other => panic!("unexpected stop {other:?}"),
        });
    }
    assert_eq!(observed, numbers(definition(lean, "competingVector")));
}
