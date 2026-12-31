//! Equal questions of a batch share one computation, and the one that a
//! serial loop runs first is the one that pays for it. Every recipe that
//! runs costs one unit besides what it charges itself.
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::{MeterReading, Usage};

use worth_query_host::{ChargedBytes, Confined, Demanded, Error, Home, Session};
use worth_query_open::{MemoBudget, RamDisk};

use super::budgets::charged;
use super::program::{
    await_raised, built, each, job, report, rigged, saved, summed, workers, Assembly, Fan, Gauge,
    Measure, Report, Said,
};
use crate::suite::fixture::{config, principal, EDITOR};

const SHARED_COST: u64 = 3;
/// The question every sharing child asks.
const SHARED: Gauge = Gauge::Key(100);

/// What one child does: charges `own`, then may ask for the answer all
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
type Outcome = (Result<u64, Option<worth_query_host::Interruption>>, u64);

const REFUSED: Result<u64, Option<worth_query_host::Interruption>> =
    Err(Some(worth_query_host::Interruption::BudgetExceeded));

/// Waits for a sibling, but not forever: a serial request has none.
fn await_sibling(ready: impl Fn() -> bool) {
    for _ in 0..200 {
        if ready() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Answers 0 for a batch that met a child's own refusal.
fn tolerant(c: &Confined<'_, Assembly, Report>, fan: &Fan) -> Said {
    match summed(c, fan) {
        Err(Demanded::Host(ref e)) if e.code() == "HOST_UNKNOWN_BOOKMARK" => Ok(0),
        answer => answer,
    }
}

/// Asks the parent of this many children for an answer in `units`.
fn ended(
    home: &Home<Assembly>,
    s: &Session<Assembly>,
    units: u64,
    children: u8,
    kept: bool,
) -> Outcome {
    let mut spent = 0;
    let ran = job(s, units).run(|ctx| {
        let fan = Fan::keys(0..children);
        let answer = match kept {
            true => saved(home, ctx, &fan),
            false => report(ctx, &fan),
        };
        spent = ctx.work().ledger().work_units();
        answer
    });
    (
        ran.map(|(answer, _)| answer).map_err(|e| e.interruption()),
        spent,
    )
}

/// Runs `children` in `units`. On several workers all of them start, and the
/// one at `first` is through with the shared answer before the others ask.
fn outcome(children: &'static [Child], units: u64, count: usize, first: usize) -> Outcome {
    let [resident, durable] = [false, true].map(|kept| ran(children, units, count, first, kept));
    assert_eq!(durable, resident, "{children:?} in {units}, {first} first");
    resident
}

/// The [`outcome`], with every answer `kept` durably or in memory only.
fn ran(children: &'static [Child], units: u64, count: usize, first: usize, kept: bool) -> Outcome {
    let (started, asked) = (AtomicUsize::new(0), AtomicBool::new(false));
    let measure = move |c: &Confined<'_, Assembly, Measure>, gauge: &Gauge| {
        let Gauge::Key(key) = gauge else {
            panic!("{gauge:?}")
        };
        let Some(child) = children.get(usize::from(*key)) else {
            charged(c, SHARED_COST)?;
            return Ok(7);
        };
        started.fetch_add(1, Ordering::SeqCst);
        if count > 0 {
            await_sibling(|| started.load(Ordering::SeqCst) >= children.len());
        }
        charged(c, child.own)?;
        if child.shares {
            let first = usize::from(*key) == first;
            if count > 0 && !first {
                await_sibling(|| asked.load(Ordering::SeqCst));
            }
            let answer = each(c, &[SHARED], false);
            asked.fetch_or(first, Ordering::SeqCst);
            answer?;
        }
        match child.refuses {
            true => Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::UnknownBookmark,
            )
            .into()),
            false => Ok(1),
        }
    };
    let (home, s) = rigged(count, measure, tolerant);
    ended(&home, &s, units, children.len().try_into().unwrap(), kept)
}

#[test]
fn an_answer_a_later_sibling_ran_ahead_for_is_paid_for_by_the_first_to_need_it() {
    const LINE: &[Child] = &[
        child(1, false, false),
        child(3, true, true),
        child(0, true, false),
    ];
    // The second child has one unit left for an answer that costs three.
    assert_eq!(outcome(LINE, 9, 0, 1), (REFUSED, 8));
    assert_eq!(outcome(LINE, 11, 0, 1), (Ok(0), 11));
    for units in 6..13 {
        let serial = outcome(LINE, units, 0, 1);
        // It tries first and is refused, or finds its sibling's answer.
        for first in [1, 2] {
            let parallel = outcome(LINE, units, 3, first);
            assert_eq!(parallel, serial, "{units} units, child {first} first");
        }
    }
}

#[test]
fn sharing_an_answer_costs_a_batch_the_same_whichever_child_computes_it() {
    const LINES: [&[Child]; 3] = [
        // The first child of a batch never runs behind another.
        &[child(3, true, true), child(0, true, false)],
        &[child(1, true, false), child(1, true, false)],
        &[
            child(0, true, false),
            child(2, false, false),
            child(1, true, false),
        ],
    ];
    for line in LINES {
        for units in 5..13 {
            let serial = outcome(line, units, 0, 0);
            for first in [0, line.len() - 1] {
                let parallel = outcome(line, units, line.len(), first);
                assert_eq!(parallel, serial, "{line:?} in {units}, {first} first");
            }
        }
    }
}

/// Two children ask the same question, for one unit, of a memo that holds
/// one entry. The second then refuses, and the parent handles that, asks the
/// question once more and charges `last`.
fn cramped(count: usize, units: u64, last: u64) -> (Outcome, usize) {
    cramped_order(count, units, last, false)
}

fn cramped_order(count: usize, units: u64, last: u64, later_first: bool) -> (Outcome, usize) {
    let later = AtomicBool::new(false);
    let computed = Arc::new(AtomicUsize::new(0));
    let ran = computed.clone();
    let config = config()
        .workers(workers(count))
        .memo_budget(MemoBudget::entries(NonZeroUsize::MIN));
    let home = built(
        &RamDisk::new(),
        config,
        move |c, gauge| {
            if *gauge == SHARED {
                ran.fetch_add(1, Ordering::SeqCst);
                charged(c, 1)?;
                return Ok(7);
            }
            if later_first && *gauge == Gauge::Key(0) {
                await_raised(&later);
            }
            let answer = each(c, &[SHARED], false)?[0];
            later.store(true, Ordering::SeqCst);
            match gauge {
                Gauge::Key(1) => Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::UnknownBookmark,
                )
                .into()),
                Gauge::Child(..)
                | Gauge::Grandchild(..)
                | Gauge::Height(_)
                | Gauge::Exists(_)
                | Gauge::Touching(_)
                | Gauge::Key(_) => Ok(answer),
            }
        },
        move |c, fan| {
            assert_eq!(tolerant(c, fan)?, 0);
            assert_eq!(each(c, &[SHARED], false)?, [7]);
            charged(c, last)?;
            Ok(1)
        },
    );
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let ended = ended(&home, &s, units, 2, false);
    (ended, computed.load(Ordering::SeqCst))
}

#[test]
fn an_answer_the_memo_has_no_room_for_is_computed_and_paid_once_in_its_request() {
    assert_eq!(cramped(0, 5, 0), ((Ok(1), 5), 1));
    assert_eq!(cramped(0, 5, 1), ((REFUSED, 5), 1));
    for (units, last) in [(3, 0), (4, 0), (5, 0), (5, 1), (6, 1)] {
        let (serial, _) = cramped(0, units, last);
        let (parallel, computed) = cramped(2, units, last);
        assert_eq!(parallel, serial, "{units} units, {last} last");
        if serial.0.is_ok() {
            assert_eq!(computed, 1, "{units} units, {last} last");
        }
    }
}

#[test]
fn a_later_siblings_leaf_is_paid_in_order_without_repeating_the_callback() {
    assert_eq!(cramped_order(2, 5, 0, true), ((Ok(1), 5), 1));
    assert_eq!(cramped_order(2, 6, 1, true), ((Ok(1), 6), 1));
}

#[test]
fn a_shared_loan_declined_without_spending_still_needs_its_question_to_fit() {
    let run = |count| {
        let published = AtomicBool::new(false);
        let measure = move |c: &Confined<'_, Assembly, Measure>, gauge: &Gauge| match gauge {
            Gauge::Key(0) => charged(c, 2),
            Gauge::Key(key @ (1 | 2)) => {
                if count > 0 && *key == 1 {
                    await_raised(&published);
                }
                let answer = each(c, &[SHARED], false);
                published.fetch_or(*key == 2, Ordering::SeqCst);
                Ok(answer?[0])
            }
            Gauge::Child(..)
            | Gauge::Grandchild(..)
            | Gauge::Height(_)
            | Gauge::Exists(_)
            | Gauge::Touching(_)
            | Gauge::Key(_) => c.with_work(|_, work| {
                // The meter declines all four units locally.
                let asked = Usage {
                    units: 4,
                    bytes: ChargedBytes::ZERO,
                };
                let reading = MeterReading::of_meter(Usage::default(), asked).unwrap();
                Ok(work.lend(|_| (reading, 0)).map_err(Error::from)?)
            }),
        };
        let (home, s) = rigged(count, measure, summed);
        ended(&home, &s, 9, 3, false).0
    };
    let serial = run(0);
    assert_eq!(
        serial,
        Err(Some(worth_query_host::Interruption::BudgetExceeded))
    );
    assert_eq!(run(3), serial);
}
