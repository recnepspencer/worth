//! Equal demands of a batch share one computation, and the demand that a
//! serial loop runs first is the one that pays for it.
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_query_host::{
    ChargedBytes, Confined, Demanded, Error, ExecutionStop, Home, MemoBudget, MeterReading,
    RamDisk, RamMedia, Reading, Stop, Usage, Work,
};

use super::program::{
    assembly, await_raised, report, workers, Assembly, Gate, Handed, Handoff, Measure, Report, GATE,
};
use crate::suite::fixture::{budget, config, principal, EDITOR};

const SHARED_COST: u64 = 3;

/// What one child does: charges `own`, then may demand the answer all
/// children share, then may refuse for a reason of its own.
#[derive(Clone, Copy, Debug)]
struct Child {
    own: u64,
    shares: bool,
    refuses: bool,
}

const fn child(own: u64, shares: bool, refuses: bool) -> Child {
    Child {
        own,
        shares,
        refuses,
    }
}

/// How the request ended, and what the parent had spent by then.
type Outcome = (Result<u64, Option<Stop>>, u64);

fn charge(work: &Work, units: u64) -> Result<(), Error> {
    Ok(work.charge(units, ChargedBytes::ZERO)?)
}

/// Waits for a sibling, but not forever: a serial request has none.
fn await_sibling(ready: impl Fn() -> bool) {
    for _ in 0..200 {
        if ready() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Runs `children` in `units`. On several workers all of them start, and the
/// one at `first` is through with the shared answer before the others ask.
fn outcome(children: &[Child], units: u64, count: usize, first: usize) -> Outcome {
    let [resident, durable] = [false, true].map(|kept| ran(children, units, count, first, kept));
    assert_eq!(durable, resident, "{children:?} in {units}, {first} first");
    resident
}

/// The [`outcome`], with every answer `kept` durably or in memory only.
fn ran(children: &[Child], units: u64, count: usize, first: usize, kept: bool) -> Outcome {
    let (home, s) = assembly(workers(count));
    let (started, asked) = (AtomicUsize::new(0), AtomicBool::new(false));
    let demands: Vec<_> = (children.iter().enumerate())
        .map(|(at, child)| (at, [u8::try_from(at).unwrap()], *child))
        .collect();
    let mut spent = 0;
    let job = s
        .compute_job(
            budget(units, 1 << 20),
            worth_query_host::CancellationSource::new().token(),
        )
        .unwrap();
    let ran = job.run(|ctx| {
        let parent = |c: &Confined<'_, Assembly>, _: &Work| {
            let answers = c.produce_ordered::<Measure, _>(
                ctx.work(),
                &demands,
                |(_, key, _)| Reading::for_rows(key, &[]),
                |c, work, (at, _, child)| {
                    started.fetch_add(1, Ordering::SeqCst);
                    if count > 0 {
                        await_sibling(|| started.load(Ordering::SeqCst) >= children.len());
                    }
                    charge(work, child.own)?;
                    if child.shares {
                        if count > 0 && *at != first {
                            await_sibling(|| asked.load(Ordering::SeqCst));
                        }
                        let shared = Reading::for_rows(b"shared", &[]);
                        let answer = c.produce::<Measure>(shared, |_, _| {
                            charge(work, SHARED_COST)?;
                            Ok(7)
                        });
                        if *at == first {
                            asked.store(true, Ordering::SeqCst);
                        }
                        answer?;
                    }
                    if child.refuses {
                        return Err(Error::UnknownBookmark.into());
                    }
                    Ok(1)
                },
            );
            match answers {
                Err(Demanded::Host(Error::UnknownBookmark)) => Ok(0),
                answers => Ok(answers?.iter().sum()),
            }
        };
        let answer = if kept {
            home.produce_persisted::<Report>(ctx, report(), parent)
        } else {
            ctx.produce::<Report>(report(), parent)
        };
        spent = ctx.work().ledger().work_units();
        Ok(answer?)
    });
    let ended = ran.map(|(answer, _)| answer).map_err(|e| e.interruption());
    (ended, spent)
}

#[test]
fn an_answer_a_later_sibling_ran_ahead_for_is_paid_for_by_the_first_to_need_it() {
    let refused = Err(Some(Stop::Execution(ExecutionStop::BudgetExceeded)));
    let line = [
        child(1, false, false),
        child(3, true, true),
        child(0, true, false),
    ];
    // The second child has one unit left for an answer that costs three.
    assert_eq!(outcome(&line, 5, 0, 1), (refused, 4));
    assert_eq!(outcome(&line, 7, 0, 1), (Ok(0), 7));
    for units in 4..9 {
        let serial = outcome(&line, units, 0, 1);
        // It tries first and is refused, or finds its sibling's answer.
        for first in [1, 2] {
            let parallel = outcome(&line, units, 3, first);
            assert_eq!(parallel, serial, "{units} units, child {first} first");
        }
    }
}

#[test]
fn sharing_an_answer_costs_a_batch_the_same_whichever_child_computes_it() {
    let lines: [&[Child]; 3] = [
        // The first child of a batch never runs behind another.
        &[child(3, true, true), child(0, true, false)],
        &[child(1, true, false), child(1, true, false)],
        &[
            child(0, true, false),
            child(2, false, false),
            child(1, true, false),
        ],
    ];
    for line in lines {
        for units in 2..9 {
            let serial = outcome(line, units, 0, 0);
            for first in [0, line.len() - 1] {
                let parallel = outcome(line, units, line.len(), first);
                assert_eq!(parallel, serial, "{line:?} in {units}, {first} first");
            }
        }
    }
}

#[test]
fn a_fallback_over_a_scopes_refusal_does_not_pay_for_the_answer_it_stands_in_for() {
    let run = |count, units| {
        let (_home, s) = assembly(workers(count));
        let ahead = AtomicBool::new(false);
        let mut spent = 0;
        let job = s
            .compute_job(
                budget(units, 1 << 20),
                worth_query_host::CancellationSource::new().token(),
            )
            .unwrap();
        let ran = job.run(|ctx| {
            let work = ctx.work();
            let answer = ctx.produce::<Report>(report(), |c, _| {
                let batch = |work: &Work, keys: &[[u8; 1]]| {
                    c.produce_ordered::<Measure, _>(
                        work,
                        keys,
                        |key| Reading::for_rows(key, &[]),
                        |_, work, key| {
                            if key[0] == 1 {
                                if count > 0 {
                                    await_sibling(|| ahead.load(Ordering::SeqCst));
                                }
                                return Err(Error::UnknownBookmark.into());
                            }
                            let paid = charge(work, SHARED_COST);
                            ahead.store(true, Ordering::SeqCst);
                            Ok(if paid.is_ok() { 7 } else { 0 })
                        },
                    )
                };
                let refused = batch(work, &[[1], [2]]);
                assert!(matches!(
                    refused,
                    Err(Demanded::Host(Error::UnknownBookmark))
                ));
                let scoped = work.nested(budget(1, 1 << 20), |work| batch(work, &[[2]]));
                assert_eq!(scoped?, [0], "the child handled its scope's refusal");
                assert_eq!(batch(work, &[[2]])?, [7]);
                charge(work, 1)?;
                Ok(7)
            });
            spent = work.ledger().work_units();
            Ok(answer?)
        });
        (
            ran.map(|(answer, _)| answer).map_err(|e| e.interruption()),
            spent,
        )
    };
    assert_eq!(
        run(0, 3),
        (Err(Some(Stop::Execution(ExecutionStop::BudgetExceeded))), 3)
    );
    assert_eq!(run(2, 3), run(0, 3));
    assert_eq!(run(0, 4), (Ok(7), 4));
    assert_eq!(run(2, 4), run(0, 4));
}

/// A home whose memo holds `entries`.
fn small_home(count: usize, entries: usize) -> Home<Assembly> {
    let entries = NonZeroUsize::new(entries).unwrap();
    let config = config()
        .workers(workers(count))
        .memo_budget(MemoBudget::entries(entries));
    Home::open(RamMedia::new(&RamDisk::new()), config)
        .unwrap()
        .0
}

/// Two children demand the same answer, for one unit. The memo holds one
/// entry, so the first child's own answer evicts it before the second asks.
/// The second then refuses, and the parent handles that and charges `last`.
fn evicted_outcome(count: usize, units: u64, last: u64) -> Outcome {
    let home = small_home(count, 1);
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let evicted = || home.memo_stats().unwrap().evictions > 0;
    let mut spent = 0;
    let job = s
        .compute_job(
            budget(units, 1 << 20),
            worth_query_host::CancellationSource::new().token(),
        )
        .unwrap();
    let ran = job.run(|ctx| {
        let answer = ctx.produce::<Report>(report(), |c, _| {
            let answers = c.produce_ordered::<Measure, _>(
                ctx.work(),
                &[[1], [2]],
                |key| Reading::for_rows(key, &[]),
                |c, work, key| {
                    let second = key[0] == 2;
                    if count > 0 && second {
                        await_sibling(evicted);
                    }
                    let shared = Reading::for_rows(b"shared", &[]);
                    let answer = c.produce::<Measure>(shared, |_, _| {
                        charge(work, 1)?;
                        Ok(7)
                    })?;
                    if second {
                        return Err(Error::UnknownBookmark.into());
                    }
                    Ok(answer)
                },
            );
            match answers {
                Err(Demanded::Host(Error::UnknownBookmark)) => charge(ctx.work(), last)?,
                answers => drop(answers?),
            }
            Ok(1)
        });
        spent = ctx.work().ledger().work_units();
        Ok(answer?)
    });
    let ended = ran.map(|(answer, _)| answer).map_err(|e| e.interruption());
    (ended, spent)
}

#[test]
fn an_answer_computed_again_after_its_eviction_is_paid_for_again() {
    let refused = Err(Some(Stop::Execution(ExecutionStop::BudgetExceeded)));
    assert_eq!(evicted_outcome(0, 2, 1), (refused, 2));
    assert_eq!(evicted_outcome(0, 3, 1), (Ok(1), 3));
    // In one unit, the second child's run ahead does not fit and runs again.
    let outcomes = |count| {
        [(1, 0), (2, 0), (2, 1), (3, 1)]
            .map(|(units, last)| (units, last, evicted_outcome(count, units, last)))
    };
    assert_eq!(outcomes(2), outcomes(0));
}

/// Three children demand the same answer, for one unit. The memo holds two
/// entries. On two workers it gives the second child the first one's answer.
/// Before that child goes on, the third evicts the answer and computes it
/// again. The second then refuses, and the parent handles that and may
/// demand the answer once more.
fn replaced_outcome(count: usize, units: u64, once_more: bool) -> Outcome {
    let home = small_home(count, 2);
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let ahead = count > 0;
    let (asked, gate) = (AtomicBool::new(false), Arc::new(Gate::default()));
    let computed = AtomicUsize::new(0);
    let shared = |c: &Confined<'_, Assembly>, work: &Work| {
        c.produce::<Handoff>(Reading::for_rows(b"shared", &[]), |_, _| {
            asked.store(true, Ordering::SeqCst);
            computed.fetch_add(1, Ordering::SeqCst);
            charge(work, 1)?;
            Ok(Handed(7))
        })
    };
    let mut spent = 0;
    let job = s
        .compute_job(
            budget(units, 1 << 20),
            worth_query_host::CancellationSource::new().token(),
        )
        .unwrap();
    let ran = job.run(|ctx| {
        let answer = ctx.produce::<Report>(report(), |c, _| {
            let answers = c.produce_ordered::<Measure, _>(
                ctx.work(),
                &[[1], [2], [3]],
                |key| Reading::for_rows(key, &[]),
                |c, work, key| {
                    if key[0] == 2 {
                        if ahead && !gate.open.load(Ordering::SeqCst) {
                            await_raised(&asked);
                            GATE.set(Some(gate.clone()));
                        }
                        shared(c, work)?;
                        return Err(Error::UnknownBookmark.into());
                    }
                    if key[0] == 3 {
                        await_raised(&gate.answered);
                        for other in [b"x", b"y"] {
                            c.produce::<Measure>(Reading::for_rows(other, &[]), |_, _| Ok(0))?;
                        }
                    }
                    let answer = shared(c, work)?.0;
                    if key[0] == 3 {
                        gate.open.store(true, Ordering::SeqCst);
                    }
                    Ok(answer)
                },
            );
            match answers {
                Err(Demanded::Host(Error::UnknownBookmark)) => {}
                answers => drop(answers?),
            }
            assert_eq!(computed.load(Ordering::SeqCst), 1 + usize::from(ahead));
            if once_more {
                shared(c, ctx.work())?;
            }
            Ok(1)
        });
        spent = ctx.work().ledger().work_units();
        Ok(answer?)
    });
    let ended = ran.map(|(answer, _)| answer).map_err(|e| e.interruption());
    (ended, spent)
}

#[test]
fn a_reader_is_charged_for_the_answer_it_was_given_and_not_for_its_replacement() {
    assert_eq!(replaced_outcome(0, 1, false), (Ok(1), 1));
    assert_eq!(replaced_outcome(2, 1, false), (Ok(1), 1));
    // The third child's run never counted, so its answer is still owed.
    assert_eq!(replaced_outcome(2, 2, true), (Ok(1), 2));
}

#[test]
fn a_shared_loan_declined_without_spending_still_needs_its_demand_to_fit() {
    let run = |count| {
        let (_home, s) = assembly(workers(count));
        let published = AtomicBool::new(false);
        let job = s
            .compute_job(
                budget(5, 1 << 20),
                worth_query_host::CancellationSource::new().token(),
            )
            .unwrap();
        job.run(|ctx| {
            Ok(ctx.produce::<Report>(report(), |c, _| {
                let answers = c.produce_ordered::<Measure, _>(
                    ctx.work(),
                    &[[0u8], [1], [2]],
                    |key| Reading::for_rows(key, &[]),
                    |c, work, key| {
                        if count > 0 && key[0] == 1 {
                            await_raised(&published);
                        }
                        if key[0] == 0 {
                            charge(work, 2)?;
                            return Ok(2);
                        }
                        let shared = Reading::for_rows(b"shared", &[]);
                        let answer = c.produce::<Measure>(shared, |_, _| {
                            // The meter declines all four units locally.
                            let asked = Usage {
                                units: 4,
                                bytes: ChargedBytes::ZERO,
                            };
                            let reading = MeterReading::of_meter(Usage::default(), asked).unwrap();
                            Ok(work.lend(|_| (reading, 0))?)
                        });
                        if key[0] == 2 {
                            published.store(true, Ordering::SeqCst);
                        }
                        answer
                    },
                )?;
                Ok(answers.iter().sum())
            })?)
        })
        .map(|(answer, _)| answer)
        .map_err(|error| error.interruption())
    };
    let serial = run(0);
    assert_eq!(
        serial,
        Err(Some(Stop::Execution(ExecutionStop::BudgetExceeded)))
    );
    assert_eq!(run(3), serial);
}
