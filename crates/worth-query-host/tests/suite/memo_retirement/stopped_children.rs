//! A parent that handles its child's refusal still cannot answer once the
//! request itself stopped: every enclosing demand refuses with the stop,
//! typed or not, and none of them is kept. A nested scope's stop is its own.

use worth_query_host::{ChargedBytes, ExecutionStop, JobContext, ProduceError};

use super::*;
use crate::suite::fixture::budget;
use crate::suite::lean_vectors::{definition, numbers};

const CHILD: i64 = 3;

fn whole(key: &'static [u8]) -> Reading<'static> {
    Reading::whole_tables(key)
}

/// A weight quoted by a parent and again by its own parent, each of which
/// answers 0 when the demand below it refuses.
fn quoted(
    ctx: &JobContext<'_, Press>,
    typed: bool,
    weigh: impl Fn() -> Result<i64, Error>,
) -> Result<i64, Error> {
    let parent = |demand: &Confined<'_, Press>| {
        let weight = demand.produce::<Weigh, _, _>(whole(b"child"), |_| weigh());
        Ok(weight.unwrap_or(0))
    };
    let host = |failure| match failure {
        ProduceError::Host(error) | ProduceError::Callback(error) => error,
    };
    match typed {
        true => (ctx.snapshot())
            .try_produce::<Quote, Error>(whole(b"outer"), |outer| {
                let inner = outer.try_produce::<Quote, Error>(whole(b"parent"), parent);
                Ok(inner.unwrap_or(0))
            })
            .map_err(host),
        false => ctx.snapshot().produce::<Quote>(whole(b"outer"), |outer| {
            let inner = outer.produce::<Quote, _, _>(whole(b"parent"), parent);
            Ok(inner.unwrap_or(0))
        }),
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
        let stop = Some(ExecutionStop::BudgetExceeded);
        assert_eq!(answer.unwrap().unwrap_err().stop(), stop, "typed: {typed}");
        assert_eq!(run.unwrap_err().stop(), stop);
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
        let stop = Some(ExecutionStop::Cancelled);
        assert_eq!(answer.unwrap().unwrap_err().stop(), stop, "typed: {typed}");
        assert_eq!(run.unwrap_err().stop(), stop);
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
    for typed in [false, true] {
        for cancels in [false, true] {
            let (home, presser) = press();
            let cancel = worth_query_host::CancellationSource::new();
            let job = presser
                .compute_job(budget(5, 1 << 20), cancel.token())
                .unwrap();
            let run = job.run(|ctx| {
                quoted(ctx, typed, || {
                    if cancels {
                        cancel.cancel();
                    }
                    drop(ctx.charge(6, 0));
                    Ok(CHILD + 1)
                })
            });
            let stop = match cancels {
                true => Some(ExecutionStop::Cancelled),
                false => Some(ExecutionStop::BudgetExceeded),
            };
            assert_eq!(run.unwrap_err().stop(), stop);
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
            observed.push(match ended.map_err(|refused| refused.stop()) {
                Ok(_) => 0,
                Err(Some(ExecutionStop::NestedBudgetExceeded)) => 1,
                Err(Some(_)) => 2,
                Err(None) => panic!("the child refused for no stop"),
            });
            observed.push(home.memo_stats().unwrap().resident as u64);
        }
    }
    assert_eq!(observed, numbers(definition(lean, "memoVector")));
}
