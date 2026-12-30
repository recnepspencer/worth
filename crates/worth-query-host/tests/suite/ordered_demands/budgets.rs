//! A budget admits what it admits on one worker, whatever ran ahead, and a
//! refusal of one request's budget never answers another request.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use worth_query_host::{
    ChargedBytes, Confined, Demanded, Error, ExecutionStop, Home, JobContext, Reading, Stop, Work,
};

use super::program::{assembly, report, request, workers, Assembly, Measure, Report};
use crate::suite::fixture::budget;

/// How a child demands its two grandchildren, each costing three units.
#[derive(Clone, Copy, Debug)]
enum Below {
    Batch,
    Loop,
}

fn metered(work: &Work, units: u64) -> Result<u64, Error> {
    work.charge(units, ChargedBytes::ZERO)?;
    Ok(units)
}

fn grandchildren(
    c: &Confined<'_, Assembly>,
    work: &Work,
    below: Below,
    first: &AtomicBool,
) -> Result<u64, Error> {
    let keys = [[8u8], [9]];
    let run = |work: &Work, key: &[u8; 1]| {
        let answer = metered(work, 3);
        if key[0] == 8 {
            first.store(true, Ordering::SeqCst);
        }
        answer
    };
    let answers = match below {
        Below::Batch => c.produce_ordered::<Measure, _>(
            work,
            &keys,
            |key| Reading::for_rows(key, &[]),
            |_, work, key| Ok(run(work, key)?),
        )?,
        Below::Loop => keys
            .iter()
            .map(|key| {
                c.produce::<Measure>(Reading::for_rows(key, &[]), |_, _| Ok(run(work, key)?))
            })
            .collect::<Result<_, _>>()?,
    };
    Ok(answers.iter().sum())
}

/// A child costing one unit, then one costing six in its grandchildren.
fn family(
    ctx: &JobContext<'_, Assembly>,
    keeper: Option<&Home<Assembly>>,
    below: Below,
    count: usize,
) -> Result<u64, Error> {
    let first = AtomicBool::new(false);
    let parent = |c: &Confined<'_, Assembly>, _: &Work| {
        let answers = c.produce_ordered::<Measure, _>(
            ctx.work(),
            &[[1u8], [2]],
            |key| Reading::for_rows(key, &[]),
            |c, work, key| match key[0] {
                1 => {
                    // On two workers, let the second child run ahead.
                    for _ in 0..200 {
                        if count == 0 || first.load(Ordering::SeqCst) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(metered(work, 1)?)
                }
                _ => Ok(grandchildren(c, work, below, &first)?),
            },
        )?;
        Ok(answers.iter().sum())
    };
    match keeper {
        Some(home) => Ok(home.produce_persisted::<Report>(ctx, report(), parent)?),
        None => Ok(ctx.produce::<Report>(report(), parent)?),
    }
}

#[test]
fn a_run_ahead_that_did_not_count_leaves_no_grandchild_to_find_for_free() {
    for (below, durable) in [
        (Below::Batch, false),
        (Below::Loop, false),
        (Below::Batch, true),
        (Below::Loop, true),
    ] {
        let run = |count, units| {
            let (home, s) = assembly(workers(count));
            let job = s
                .compute_job(
                    budget(units, 1 << 20),
                    worth_query_host::CancellationSource::new().token(),
                )
                .unwrap();
            let ran = job.run(|ctx| family(ctx, durable.then_some(&home), below, count));
            ran.map(|(answer, ledger)| (answer, ledger.work_units()))
                .map_err(|error| error.interruption())
        };
        for units in [5, 6, 7, 8] {
            let serial = run(0, units);
            let expected = match units {
                7.. => Ok((7, 7)),
                _ => Err(Some(Stop::Execution(ExecutionStop::BudgetExceeded))),
            };
            assert_eq!(serial, expected, "{below:?} in {units} units");
            assert_eq!(run(2, units), serial, "{below:?} in {units} units");
        }
    }
}

#[test]
fn a_demand_repeated_after_a_refused_batch_pays_for_what_ran_ahead_of_it() {
    let spent = |count| {
        let (_home, s) = assembly(workers(count));
        let ahead = AtomicBool::new(false);
        let job = s
            .compute_job(
                budget(100, 1 << 20),
                worth_query_host::CancellationSource::new().token(),
            )
            .unwrap();
        let ran = job.run(|ctx| {
            Ok(ctx.produce::<Report>(report(), |c, _| {
                let batch = |work: &Work, keys: &[[u8; 1]]| {
                    c.produce_ordered::<Measure, _>(
                        work,
                        keys,
                        |key| Reading::for_rows(key, &[]),
                        |c, work, key| match key[0] {
                            1 => {
                                for _ in 0..200 {
                                    if count == 0 || ahead.load(Ordering::SeqCst) {
                                        break;
                                    }
                                    std::thread::sleep(Duration::from_millis(5));
                                }
                                Err(Error::UnknownBookmark.into())
                            }
                            _ => {
                                let below = Reading::for_rows(b"below", &[]);
                                let answer =
                                    c.produce::<Measure>(below, |_, _| Ok(metered(work, 3)?));
                                ahead.store(true, Ordering::SeqCst);
                                answer
                            }
                        },
                    )
                };
                let work = ctx.work();
                let refused = batch(work, &[[1], [2]]);
                assert!(matches!(
                    refused,
                    Err(Demanded::Host(Error::UnknownBookmark))
                ));
                // A scope that cannot pay settles nothing.
                let scope = budget(1, 1 << 20);
                let refused = work.nested(scope, |work| batch(work, &[[2]]));
                let stop = Some(ExecutionStop::NestedBudgetExceeded);
                assert_eq!(refused.unwrap_err().stop(), stop);
                assert_eq!(batch(work, &[[2]])?, [3]);
                // Paid for once, it is free again.
                Ok(batch(work, &[[2], [3]])?.iter().sum())
            })?)
        });
        let (answer, ledger) = ran.unwrap();
        (answer, ledger.work_units())
    };
    assert_eq!(spent(0), (6, 3));
    assert_eq!(spent(2), spent(0));
}

/// Where the refusal of the scope's budget is turned into the answer 0.
#[derive(Clone, Copy, Debug)]
enum Handler {
    /// The parent, around a batch it runs in the scope.
    AroundBatch,
    /// The parent, around one plain demand whose callback opens the scope.
    AroundDemand,
    /// The child of a batch, which goes on past the refused charge.
    Child,
}

/// One child costing `cost`, in a scope that may spend `ceiling`.
fn scoped(
    ctx: &JobContext<'_, Assembly>,
    by: Handler,
    ceiling: u64,
    runs: &AtomicU64,
) -> Result<u64, Error> {
    let cost = 5;
    Ok(ctx.produce::<Report>(report(), |c, _| {
        runs.fetch_add(1, Ordering::SeqCst);
        let reading = Reading::for_rows(b"scoped", &[]);
        let scope = budget(ceiling, 1 << 20);
        match by {
            Handler::AroundBatch | Handler::Child => {
                let answers = ctx.work().nested(scope, |work| {
                    c.produce_ordered::<Measure, _>(
                        work,
                        &[()],
                        |()| reading,
                        |_, work, ()| match (metered(work, cost), by) {
                            (Err(_), Handler::Child) => Ok(0),
                            (answer, _) => Ok(answer?),
                        },
                    )
                });
                match answers {
                    Ok(answers) => Ok(answers.iter().sum()),
                    Err(error) => {
                        let stop = Some(ExecutionStop::NestedBudgetExceeded);
                        assert_eq!(error.stop(), stop);
                        Ok(0)
                    }
                }
            }
            Handler::AroundDemand => Ok(c
                .produce::<Measure>(reading, |_, _| {
                    Ok(ctx.work().nested(scope, |work| metered(work, cost))?)
                })
                .unwrap_or(0)),
        }
    })?)
}

#[test]
fn an_answer_over_a_scopes_spent_budget_is_not_kept_for_an_ampler_one() {
    for count in [0, 2] {
        for by in [Handler::AroundBatch, Handler::AroundDemand, Handler::Child] {
            let (home, s) = assembly(workers(count));
            let runs = AtomicU64::new(0);
            let ask = |ceiling| request(&s, |ctx| scoped(ctx, by, ceiling, &runs)).unwrap();
            assert_eq!(ask(2), 0, "{by:?}: the scope refused and it was handled");
            assert_eq!(home.memo_stats().unwrap().resident, 0, "{by:?}");
            assert_eq!(ask(9), 5, "{by:?}: the ampler scope admits the child");
            assert_eq!(ask(9), 5);
            assert_eq!(runs.load(Ordering::SeqCst), 2, "{by:?}: that one is kept");
        }
    }
}

#[test]
fn an_answer_over_the_requests_spent_budget_is_not_kept_for_the_next() {
    let (_home, s) = assembly(workers(0));
    let ask = |units| {
        let job = s
            .compute_job(
                budget(units, 1 << 20),
                worth_query_host::CancellationSource::new().token(),
            )
            .unwrap();
        job.run(|ctx| {
            Ok(ctx.produce::<Report>(report(), |c, _| {
                let child = Reading::for_rows(b"plain", &[]);
                Ok(
                    c.produce::<Measure>(child, |_, _| Ok(metered(ctx.work(), 5)?))
                        .unwrap_or(0),
                )
            })?)
        })
    };
    let stop = Some(Stop::Execution(ExecutionStop::BudgetExceeded));
    assert_eq!(ask(2).unwrap_err().interruption(), stop);
    assert_eq!(ask(9).unwrap().0, 5);
}
