//! A budget admits what it admits on one worker, whatever ran ahead, and a
//! refusal of one request's budget never answers another request. Every
//! recipe that runs costs one unit besides what it charges itself.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_query_host::{ChargedBytes, Confined, Demanded, Error, Work};

use super::program::{
    brought, each, job, report, request, rigged, saved, summed, Assembly, Fan, Gauge, Measure, Said,
};
use crate::suite::fixture::budget;

pub(super) fn metered(work: &Work, units: u64) -> Result<u64, Error> {
    work.charge(units, ChargedBytes::ZERO)?;
    Ok(units)
}

/// Charges `units` in the request of the recipe `c` answers for.
pub(super) fn charged<W: worth_query_decl::lowering::WorthProducer>(
    c: &Confined<'_, Assembly, W>,
    units: u64,
) -> Result<u64, Demanded<W::Refusal>> {
    c.with_work(|_, work| Ok(metered(work, units)?))
}

/// Gives a sibling on another worker the time to raise `flag`.
fn await_sibling(flag: &AtomicBool) {
    for _ in 0..200 {
        if flag.load(Ordering::SeqCst) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Key 1 costs one unit of its own. Key 2 asks for 8 and 9, which cost three
/// each, in a loop or as one batch.
fn family(
    count: usize,
    batch: bool,
) -> impl Fn(&Confined<'_, Assembly, Measure>, &Gauge) -> Said + Send + Sync {
    let first = Arc::new(AtomicBool::new(false));
    move |c, gauge| {
        let Gauge::Key(key) = gauge else {
            panic!("{gauge:?}")
        };
        match key {
            1 => {
                // On two workers, let the second child run ahead.
                if count > 0 {
                    await_sibling(&first);
                }
                charged(c, 1)
            }
            2 => Ok(each(c, &[Gauge::Key(8), Gauge::Key(9)], batch)?
                .iter()
                .sum()),
            _ => {
                let answer = charged(c, 3);
                first.fetch_or(*key == 8, Ordering::SeqCst);
                answer
            }
        }
    }
}

#[test]
fn a_run_ahead_that_did_not_count_leaves_no_grandchild_to_find_for_free() {
    // Five recipes, and seven units of their own.
    const FULL: u64 = 12;
    for (batch, durable) in [(true, false), (false, false), (true, true), (false, true)] {
        let run = |count, units| {
            let (home, s) = rigged(count, family(count, batch), summed);
            let fan = Fan::keys([1, 2]);
            let ran = job(&s, units).run(|ctx| match durable {
                true => saved(&home, ctx, &fan),
                false => report(ctx, &fan),
            });
            ran.map(|(answer, ledger)| (answer, ledger.work_units()))
                .map_err(|error| error.interruption())
        };
        for units in FULL - 4..=FULL + 1 {
            let serial = run(0, units);
            let expected = match units {
                FULL.. => Ok((7, FULL)),
                _ => Err(Some(worth_query_host::Interruption::BudgetExceeded)),
            };
            assert_eq!(serial, expected, "batch {batch} in {units} units");
            assert_eq!(run(2, units), serial, "batch {batch} in {units} units");
        }
    }
}

#[test]
fn a_question_repeated_after_a_refused_batch_pays_for_what_ran_ahead_of_it() {
    let spent = |count| {
        let ahead = AtomicBool::new(false);
        let measure = move |c: &Confined<'_, Assembly, Measure>, gauge: &Gauge| match gauge {
            Gauge::Key(1) => {
                if count > 0 {
                    await_sibling(&ahead);
                }
                Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::UnknownBookmark,
                )
                .into())
            }
            Gauge::Key(9) => charged(c, 3),
            Gauge::Child(..)
            | Gauge::Grandchild(..)
            | Gauge::Height(_)
            | Gauge::Exists(_)
            | Gauge::Touching(_)
            | Gauge::Key(_) => {
                let below = each(c, &[Gauge::Key(9)], false)?;
                ahead.store(true, Ordering::SeqCst);
                Ok(below[0])
            }
        };
        let (_home, s) = rigged(count, measure, |c, _| {
            let batch = |keys: &[u8]| {
                each(
                    c,
                    &keys.iter().copied().map(Gauge::Key).collect::<Vec<_>>(),
                    true,
                )
            };
            let refused = batch(&[1, 2]);
            assert!(matches!(
                refused,
                Err(Demanded::Host(ref e)) if e.code() == "HOST_UNKNOWN_BOOKMARK"
            ));
            assert_eq!(batch(&[2])?, [3]);
            // Paid for once, it is free again.
            Ok(batch(&[2, 3])?.iter().sum())
        });
        let ran = job(&s, 100).run(|ctx| report(ctx, &Fan::keys([])));
        let (answer, ledger) = ran.unwrap();
        (answer, ledger.work_units())
    };
    // The parent, 1, 2, 9 with its three units, and 3.
    assert_eq!(spent(0), (6, 8));
    assert_eq!(spent(2), spent(0));
}

/// Who makes an answer of the refusal of a scope's budget.
#[derive(Clone, Copy, Debug)]
enum Handler {
    Parent,
    Child,
}

#[test]
fn an_answer_over_a_scopes_spent_budget_is_not_kept() {
    for count in [0, 2] {
        for by in [Handler::Parent, Handler::Child] {
            // The key is what the scope may spend on five units.
            let measure = move |c: &Confined<'_, Assembly, Measure>, gauge: &Gauge| {
                let Gauge::Key(ceiling) = gauge else {
                    panic!("{gauge:?}")
                };
                let scope = budget(u64::from(*ceiling), 1 << 20);
                c.with_work(|_, work| {
                    let spent = work.nested(scope, |work| metered(work, 5));
                    match (spent, by) {
                        (Err(error), Handler::Child) => {
                            let stop = Some(worth_query_host::Interruption::NestedBudgetExceeded);
                            assert_eq!(error.interruption(), stop);
                            Ok(0)
                        }
                        (spent, _) => Ok(spent?),
                    }
                })
            };
            let parents = Arc::new(AtomicU64::new(0));
            let ran = parents.clone();
            let (home, s) = rigged(count, measure, move |c, fan| {
                ran.fetch_add(1, Ordering::SeqCst);
                match (brought(c, fan), by) {
                    (Err(_), Handler::Parent) => Ok(0),
                    (answer, _) => answer,
                }
            });
            let ask = |ceiling| request(&s, |ctx| report(ctx, &Fan::keys([ceiling]))).unwrap();
            for run in 1..3 {
                assert_eq!(ask(2), 0, "{by:?}: the scope refused and it was handled");
                assert_eq!(parents.load(Ordering::SeqCst), run, "{by:?}: never kept");
                assert_eq!(
                    worth_query_ops::OpsHome::new(&home)
                        .memo_stats()
                        .unwrap()
                        .resident,
                    0,
                    "{by:?}"
                );
            }
            assert_eq!(ask(9), 5, "{by:?}: the ampler scope admits the child");
            assert_eq!(ask(9), 5);
            assert_eq!(
                parents.load(Ordering::SeqCst),
                3,
                "{by:?}: that one is kept"
            );
        }
    }
}

#[test]
fn an_answer_over_the_requests_spent_budget_is_not_kept_for_the_next() {
    let measure = |c: &Confined<'_, Assembly, Measure>, _: &Gauge| charged(c, 5);
    let (_home, s) = rigged(0, measure, |c, fan| Ok(brought(c, fan).unwrap_or(0)));
    let ask = |units| job(&s, units).run(|ctx| report(ctx, &Fan::keys([1])));
    let stop = Some(worth_query_host::Interruption::BudgetExceeded);
    assert_eq!(ask(4).unwrap_err().interruption(), stop);
    assert_eq!(ask(9).unwrap().0, 5);
}
