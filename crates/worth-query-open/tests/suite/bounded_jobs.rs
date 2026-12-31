//! A managed compute job spends within the caller's budget narrowed to the
//! home's operator ceiling. Passing it or being cancelled ends the job:
//! the run refuses even when the callback ignored the refused charge.
//! Applications cannot reach an unbounded budget, root work, a token that
//! never stops or an unmetered worker pool through the facade, nor read an
//! unbounded budget back out of the platform-owned work an action runs on.

use worth_query_host::{ChargedBytes, Error, Home, Session, Work};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{OpsSessionExt, PinnedSnapshotOpsExt};

use super::fixture::{budget, config, open_on, principal, Cad, EDITOR};

/// A session on a home whose operator ceiling is `max_job`.
fn editor_under(max_job: worth_query_host::ExecutionBudget) -> (Home<Cad>, Session<Cad>) {
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config().execution(worth_query_open::ExecutionProfile {
            managed_jobs: max_job,
            ..Default::default()
        }),
    );
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, session)
}

fn ceilings(work: &Work) -> (Option<u64>, Option<u64>) {
    (
        work.work_unit_ceiling(),
        worth_query_host::Work::byte_ceiling(work).map(ChargedBytes::get),
    )
}

fn stop<R: std::fmt::Debug>(run: Result<R, Error>) -> Option<worth_query_host::Interruption> {
    run.unwrap_err().interruption()
}

#[test]
fn the_operator_ceiling_narrows_a_larger_caller_budget() {
    let (_home, session) = editor_under(budget(5, 64));
    let job = session
        .pin()
        .unwrap()
        .compute_job(
            budget(1_000, 1 << 20),
            worth_query_ops::CancellationSource::new().token(),
        )
        .unwrap();
    let seen = job.run(|ctx| Ok(ceilings(ctx.work()))).unwrap().0;
    assert_eq!(
        seen,
        (Some(5), Some(64)),
        "the run reads the narrowed budget"
    );
    let refused = job.run(|ctx| ctx.charge(6, 0));
    assert!(
        matches!(
            refused.as_ref().map_err(worth_query_runtime::error_inner),
            Err(worth_query_runtime::ErrorInner::Exec(
                worth_exec::Error::WorkCeilingReached { ceiling: 5 }
            ))
        ),
        "{refused:?}"
    );
    let bytes = job.run(|ctx| ctx.charge(1, 65));
    assert_eq!(
        stop(bytes),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
    // A caller budget tighter than the ceiling is kept as it is.
    let tight = session
        .pin()
        .unwrap()
        .compute_job(
            budget(2, 8),
            worth_query_ops::CancellationSource::new().token(),
        )
        .unwrap();
    assert_eq!(
        tight.run(|ctx| Ok(ceilings(ctx.work()))).unwrap().0,
        (Some(2), Some(8))
    );
}

#[test]
fn a_run_whose_callback_swallows_a_budget_refusal_still_refuses() {
    let (_home, session) = editor_under(budget(1_000, 1 << 20));
    let job = session
        .pin()
        .unwrap()
        .compute_job(
            budget(5, 1 << 20),
            worth_query_ops::CancellationSource::new().token(),
        )
        .unwrap();
    let direct = job.run(|ctx| {
        let _ignored = ctx.charge(10, 0);
        Ok(42)
    });
    assert_eq!(
        stop(direct),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
    let nested = job.run(|ctx| {
        let tried = ctx.work().map_ordered(&[3u64, 3], |piece, &units| {
            Ok::<_, Error>(piece.charge(units, ChargedBytes::ZERO).is_ok())
        })?;
        assert_eq!(tried, [true, false], "the second item was refused");
        Ok(42)
    });
    assert_eq!(
        stop(nested),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
    let within = job.run(|ctx| ctx.charge(5, 0).map(|()| 42)).unwrap();
    assert_eq!((within.0, within.1.work_units()), (42, 5));
}

#[test]
fn a_run_whose_callback_swallows_a_cancel_still_refuses() {
    let (_home, session) = editor_under(budget(1_000, 1 << 20));
    let cancel = worth_query_ops::CancellationSource::new();
    let job = session
        .pin()
        .unwrap()
        .compute_job(budget(100, 1 << 20), cancel.token())
        .unwrap();
    let swallowed = job.run(|ctx| {
        cancel.cancel();
        let _ignored = ctx.check_stop();
        Ok(42)
    });
    assert_eq!(
        stop(swallowed),
        Some(worth_query_host::Interruption::Cancelled)
    );
}

#[test]
fn the_held_pin_survives_a_later_commit() {
    use super::fixture::{editor_home, text, InsertPart};
    use worth_query_host::Run;
    use worth_query_ops::CancellationSource;
    let (_home, session) = editor_home();
    let shown = session.pin().unwrap();
    session
        .act(Run::fresh(InsertPart {
            scope: None,
            name: text("later"),
            x: 1,
            y: 2,
        }))
        .unwrap();
    assert_ne!(shown.commit(), session.pin().unwrap().commit());
    let job = shown
        .compute_job(budget(100, 1024), CancellationSource::new().token())
        .unwrap();
    assert_eq!(
        job.run(|ctx| Ok(ctx.snapshot().commit())).unwrap().0,
        shown.commit()
    );
}

#[test]
fn detached_work_settles_and_cannot_hide_a_stop() {
    use worth_query_open::ExecutionRequestPolicy::Serial;
    use worth_query_ops::detached_compute;
    use worth_query_ops::CancellationSource;
    let source = CancellationSource::new();
    let run = |n| {
        detached_compute(Serial, budget(3, 8), source.token(), |work| {
            let _ = work.charge(n, ChargedBytes::ZERO);
            Ok(7)
        })
    };
    assert_eq!(run(3).unwrap().1.work_units(), 3);
    assert_eq!(
        stop(run(4)),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
    source.time_out();
    assert_eq!(stop(run(0)), Some(worth_query_host::Interruption::TimedOut));
}

#[test]
fn withdrawing_the_obligation_stops_the_job_on_the_shown_pin() {
    use worth_query_host::DisplayQuestion;
    let (_home, session) = editor_under(budget(10, 64));
    let row = super::live_queries::insert(&session, "held", 1);
    let shown = session.durable_shown().unwrap();
    let mut jobs = DisplayQuestion::<super::fixture::Cad, super::fixture::Screening, i64>::new();
    let mut launched = None;
    jobs.want(&shown, row, |ticket, _, stop| {
        launched = Some((ticket, shown.pin().compute_job(budget(5, 64), stop)?));
        Ok(())
    })
    .unwrap();
    let (_, job) = launched.unwrap();
    let result = job.run(|ctx| {
        ctx.charge(2, 1)?;
        jobs.withdraw();
        assert_eq!(ctx.work().checkpoint(), Err(worth_exec::Error::Cancelled));
        assert_eq!(ctx.work().ledger().work_units(), 2);
        Ok(42)
    });
    assert_eq!(
        stop(result),
        Some(worth_query_host::Interruption::Cancelled)
    );
}

#[test]
fn independent_jobs_reuse_the_configured_home_workers() {
    use std::sync::Barrier;
    use worth_query_open::ExecutionRequestPolicy;
    use worth_query_ops::CancellationSource;
    let policy = ExecutionRequestPolicy::Automatic(2.try_into().unwrap());
    let home = open_on(RamMedia::new(&RamDisk::new()), config().workers(policy));
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let caller = std::thread::current().id();
    let run = || {
        let job = session
            .pin()
            .unwrap()
            .compute_job(budget(100, 1024), CancellationSource::new().token())
            .unwrap();
        let gate = Barrier::new(2);
        job.run(|ctx| {
            assert_eq!(ctx.work().policy(), policy);
            ctx.work().map_ordered(&[(); 2], |_, ()| {
                gate.wait();
                Ok(std::thread::current().id())
            })
        })
        .unwrap()
        .0
        .into_iter()
        .find(|id| *id != caller)
        .unwrap()
    };
    assert_eq!(run(), run());
}
