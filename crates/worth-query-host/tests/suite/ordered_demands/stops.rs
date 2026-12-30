//! A stopped batch refuses with its stop, and nothing it interrupted is
//! kept or served as an answer: not a child that carried on, not a parent
//! that handled the refusal.
use std::sync::atomic::{AtomicU64, Ordering};

use worth_query_host::{Confined, Error, ExecutionStop, JobContext, Reading, Session, Stop, Work};

use super::program::{assembly, report, request, workers, Assembly, Measure, Report};
use crate::suite::fixture::budget;

const KEYS: [[u8; 1]; 4] = [[1], [2], [3], [4]];

/// A parent that answers 0 however its batch refused.
fn tolerant(
    ctx: &JobContext<'_, Assembly>,
    seen: &mut Option<Error>,
    child: impl Fn(&Confined<'_, Assembly>, &Work, u64) -> Result<u64, Error> + Sync,
) -> Result<u64, Error> {
    Ok(ctx.produce::<Report>(report(), |c, _| {
        let answers = c.produce_ordered::<Measure, _>(
            ctx.work(),
            &KEYS,
            |key| Reading::for_rows(key, &[]),
            |c, work, key| Ok(child(c, work, u64::from(key[0]))?),
        );
        match answers {
            Ok(answers) => Ok(answers.iter().sum()),
            Err(error) => {
                *seen = Some(error.into());
                Ok(0)
            }
        }
    })?)
}

/// The same parent on an unhurried request, with the children it ran.
fn afterwards(s: &Session<Assembly>) -> (u64, Vec<u64>) {
    let runs = AtomicU64::new(0);
    let answer = request(s, |ctx| {
        tolerant(ctx, &mut None, |_, _, key| {
            runs.fetch_or(1 << key, Ordering::SeqCst);
            Ok(key)
        })
    })
    .unwrap();
    let runs = runs.into_inner();
    (
        answer,
        (1..=4).filter(|key| runs & (1 << key) != 0).collect(),
    )
}

#[test]
fn a_cancelled_batch_refuses_and_leaves_no_answer_that_carried_on() {
    for count in [0, 4] {
        let (home, s) = assembly(workers(count));
        let cancel = worth_query_host::CancellationSource::new();
        let job = s
            .compute_job(budget(1_000, 1 << 20), cancel.token())
            .unwrap();
        let mut seen = None;
        let stopped = job.run(|ctx| {
            let answer = tolerant(ctx, &mut seen, |_, _, _| {
                // Every child is interrupted, and none of them looks.
                cancel.cancel();
                Ok(99)
            });
            // The parent answered 0, which the stop overrides.
            assert_eq!(
                answer.unwrap_err().interruption(),
                Some(Stop::Execution(ExecutionStop::Cancelled))
            );
            Ok(())
        });
        assert_eq!(
            stopped.unwrap_err().interruption(),
            Some(Stop::Execution(ExecutionStop::Cancelled))
        );
        assert_eq!(
            seen.unwrap().interruption(),
            Some(Stop::Execution(ExecutionStop::Cancelled))
        );
        assert_eq!(home.memo_stats().unwrap().resident, 0);
        assert_eq!(afterwards(&s), (10, vec![1, 2, 3, 4]), "{count} workers");
    }
}

#[test]
fn a_batch_past_its_budget_stops_where_a_serial_one_does() {
    let observe = |count| {
        let (_home, s) = assembly(workers(count));
        // The first two children fit, the third passes the ceiling.
        let job = s
            .compute_job(
                budget(5, 1 << 20),
                worth_query_host::CancellationSource::new().token(),
            )
            .unwrap();
        let mut seen = None;
        let stop = Some(Stop::Execution(ExecutionStop::BudgetExceeded));
        let stopped = job.run(|ctx| {
            let answer = tolerant(ctx, &mut seen, |_, work, key| {
                let _ignored = work.charge(2, worth_query_host::ChargedBytes::ZERO);
                Ok(key)
            });
            assert_eq!(answer.unwrap_err().interruption(), stop);
            Ok(())
        });
        assert_eq!(stopped.unwrap_err().interruption(), stop);
        assert_eq!(seen.unwrap().interruption(), stop);
        assert_eq!(afterwards(&s).0, 10, "the handled refusal was not kept");
        // Ample for each child alone, so a worker may finish the third one
        // early. It still counts in demand order.
        let job = s
            .compute_job(
                budget(5, 1 << 20),
                worth_query_host::CancellationSource::new().token(),
            )
            .unwrap();
        let spent = job.run(|ctx| tolerant(ctx, &mut None, |_, _, _| panic!("kept")));
        assert_eq!(spent.unwrap().1.work_units(), 0, "warm answers are free");
    };
    for count in [0, 1, 4] {
        observe(count);
    }
}

#[test]
fn a_batch_charges_the_request_the_same_on_any_number_of_workers() {
    let spent = |count| {
        let (_home, s) = assembly(workers(count));
        let job = s
            .compute_job(
                budget(1_000, 1 << 20),
                worth_query_host::CancellationSource::new().token(),
            )
            .unwrap();
        let (sum, ledger) = job
            .run(|ctx| {
                tolerant(ctx, &mut None, |_, work, key| {
                    work.charge(key, worth_query_host::ChargedBytes::new(key))?;
                    Ok(key)
                })
            })
            .unwrap();
        (sum, ledger.work_units(), ledger.charged_bytes().get())
    };
    assert_eq!(spent(0), (10, 10, 10));
    assert_eq!(spent(4), spent(0));
}

#[test]
fn a_panicking_child_refuses_the_batch_and_releases_everyone_waiting_on_it() {
    for count in [0, 4] {
        let (home, s) = assembly(workers(count));
        let mut seen = None;
        let handled = request(&s, |ctx| {
            tolerant(ctx, &mut seen, |_, _, key| {
                assert!(key != 2, "the second child gives up");
                Ok(key)
            })
        });
        assert_eq!(handled.unwrap(), 0);
        let stats = home.diagnostics().reading_stats();
        assert_eq!((stats.staged, stats.read_units), (0, 0));
        assert!(
            matches!(
                seen,
                Some(Error::DemandStopped(ExecutionStop::WorkerPanicked))
            ),
            "{seen:?}"
        );
        let (answer, runs) = afterwards(&s);
        assert_eq!(answer, 10, "the fallback was not kept");
        assert!(runs.contains(&2), "the panicked child runs again");
    }
}
