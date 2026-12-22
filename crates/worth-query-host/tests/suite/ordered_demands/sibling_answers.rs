//! Equal demands of a batch share one computation, and the demand that a
//! serial loop runs first is the one that pays for it.
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use worth_query_host::{
    ChargedBytes, Error, ExecutionStop, Home, MemoBudget, RamDisk, RamMedia, Reading, Work,
};

use super::program::{assembly, report, workers, Assembly, Measure, Report};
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
type Outcome = (Result<u64, Option<ExecutionStop>>, u64);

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
    let (_home, s) = assembly(workers(count));
    let (started, asked) = (AtomicUsize::new(0), AtomicBool::new(false));
    let demands: Vec<_> = (children.iter().enumerate())
        .map(|(at, child)| (at, [u8::try_from(at).unwrap()], *child))
        .collect();
    let mut spent = 0;
    let job = s.compute_job("shared", budget(units, 1 << 20)).unwrap();
    let ran = job.run(|ctx| {
        let answer = ctx.snapshot().produce::<Report>(report(), |c| {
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
                        let answer = c.produce::<Measure, _, _>(shared, |_| {
                            charge(work, SHARED_COST)?;
                            Ok(7)
                        });
                        if *at == first {
                            asked.store(true, Ordering::SeqCst);
                        }
                        answer?;
                    }
                    if child.refuses {
                        return Err(Error::UnknownBookmark);
                    }
                    Ok(1)
                },
            );
            match answers {
                Err(Error::UnknownBookmark) => Ok(0),
                answers => Ok(answers?.iter().sum()),
            }
        });
        spent = ctx.work().ledger().work_units();
        answer
    });
    let ended = ran.map(|(answer, _)| answer).map_err(|e| e.stop());
    (ended, spent)
}

#[test]
fn an_answer_a_later_sibling_ran_ahead_for_is_paid_for_by_the_first_to_need_it() {
    let refused = Err(Some(ExecutionStop::BudgetExceeded));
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
        let job = s.compute_job("fallback", budget(units, 1 << 20)).unwrap();
        let ran = job.run(|ctx| {
            let work = ctx.work();
            let answer = ctx.snapshot().produce::<Report>(report(), |c| {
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
                                return Err(Error::UnknownBookmark);
                            }
                            let paid = charge(work, SHARED_COST);
                            ahead.store(true, Ordering::SeqCst);
                            Ok(if paid.is_ok() { 7 } else { 0 })
                        },
                    )
                };
                let refused = batch(work, &[[1], [2]]);
                assert!(matches!(refused, Err(Error::UnknownBookmark)));
                let scoped = work.nested(budget(1, 1 << 20), |work| batch(work, &[[2]]));
                assert_eq!(scoped?, [0], "the child handled its scope's refusal");
                assert_eq!(batch(work, &[[2]])?, [7]);
                charge(work, 1)?;
                Ok(7)
            });
            spent = work.ledger().work_units();
            answer
        });
        (ran.map(|(answer, _)| answer).map_err(|e| e.stop()), spent)
    };
    assert_eq!(run(0, 3), (Err(Some(ExecutionStop::BudgetExceeded)), 3));
    assert_eq!(run(2, 3), run(0, 3));
    assert_eq!(run(0, 4), (Ok(7), 4));
    assert_eq!(run(2, 4), run(0, 4));
}

/// Two children demand the same answer, for one unit. The memo holds one
/// entry, so the first child's own answer evicts it before the second asks.
/// The second then refuses, and the parent handles that and charges `last`.
fn evicted_outcome(count: usize, units: u64, last: u64) -> Outcome {
    let config = config()
        .workers(workers(count))
        .memo_budget(MemoBudget::entries(NonZeroUsize::MIN));
    let (home, _) = Home::<Assembly>::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let evicted = || home.memo_stats().unwrap().evictions > 0;
    let mut spent = 0;
    let job = s.compute_job("evicted", budget(units, 1 << 20)).unwrap();
    let ran = job.run(|ctx| {
        let answer = ctx.snapshot().produce::<Report>(report(), |c| {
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
                    let answer = c.produce::<Measure, _, _>(shared, |_| {
                        charge(work, 1)?;
                        Ok(7)
                    })?;
                    if second {
                        return Err(Error::UnknownBookmark);
                    }
                    Ok(answer)
                },
            );
            match answers {
                Err(Error::UnknownBookmark) => charge(ctx.work(), last)?,
                answers => drop(answers?),
            }
            Ok(1)
        });
        spent = ctx.work().ledger().work_units();
        answer
    });
    let ended = ran.map(|(answer, _)| answer).map_err(|e| e.stop());
    (ended, spent)
}

#[test]
fn an_answer_computed_again_after_its_eviction_is_paid_for_again() {
    let refused = Err(Some(ExecutionStop::BudgetExceeded));
    assert_eq!(evicted_outcome(0, 2, 1), (refused, 2));
    assert_eq!(evicted_outcome(0, 3, 1), (Ok(1), 3));
    // In one unit, the second child's run ahead does not fit and runs again.
    let outcomes = |count| {
        [(1, 0), (2, 0), (2, 1), (3, 1)]
            .map(|(units, last)| (units, last, evicted_outcome(count, units, last)))
    };
    assert_eq!(outcomes(2), outcomes(0));
}
