//! A managed compute job spends within the caller's budget narrowed to the
//! home's operator ceiling. Passing it or being cancelled ends the job:
//! the run refuses even when the callback ignored the refused charge.
//! Applications cannot reach an unbounded budget, root work, a token that
//! never stops or an unmetered worker pool through the facade, nor read an
//! unbounded budget back out of the platform-owned work an action runs on.

use worth_query_host::{
    ChargedBytes, Error, ExecutionStop, Home, RamDisk, RamMedia, Session, Work,
};

use super::fixture::{budget, config, open_on, principal, Cad, EDITOR};

/// A session on a home whose operator ceiling is `max_job`.
fn editor_under(max_job: worth_query_host::ExecutionBudget) -> (Home<Cad>, Session<Cad>) {
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config().max_job_budget(max_job),
    );
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, session)
}

fn ceilings(work: &Work) -> (Option<u64>, Option<u64>) {
    (
        work.work_unit_ceiling(),
        work.byte_ceiling().map(ChargedBytes::get),
    )
}

fn stop<R: std::fmt::Debug>(run: Result<R, Error>) -> Option<ExecutionStop> {
    run.unwrap_err().stop()
}

#[test]
fn the_operator_ceiling_narrows_a_larger_caller_budget() {
    let (_home, session) = editor_under(budget(5, 64));
    let job = session.compute_job(budget(1_000, 1 << 20)).unwrap();
    let seen = job.run(|ctx| Ok(ceilings(ctx.work()))).unwrap().0;
    assert_eq!(
        seen,
        (Some(5), Some(64)),
        "the run reads the narrowed budget"
    );
    let refused = job.run(|ctx| ctx.charge(6, 0));
    assert!(
        matches!(
            refused,
            Err(Error::Exec(worth_exec::Error::WorkCeilingReached {
                ceiling: 5
            }))
        ),
        "{refused:?}"
    );
    let bytes = job.run(|ctx| ctx.charge(1, 65));
    assert_eq!(stop(bytes), Some(ExecutionStop::BudgetExceeded));
    // A caller budget tighter than the ceiling is kept as it is.
    let tight = session.compute_job(budget(2, 8)).unwrap();
    assert_eq!(
        tight.run(|ctx| Ok(ceilings(ctx.work()))).unwrap().0,
        (Some(2), Some(8))
    );
}

#[test]
fn a_run_whose_callback_swallows_a_budget_refusal_still_refuses() {
    let (_home, session) = editor_under(budget(1_000, 1 << 20));
    let job = session.compute_job(budget(5, 1 << 20)).unwrap();
    let direct = job.run(|ctx| {
        let _ignored = ctx.charge(10, 0);
        Ok(42)
    });
    assert_eq!(stop(direct), Some(ExecutionStop::BudgetExceeded));
    let nested = job.run(|ctx| {
        let tried = ctx.work().map_ordered(&[3u64, 3], |piece, &units| {
            Ok::<_, Error>(piece.charge(units, ChargedBytes::ZERO).is_ok())
        })?;
        assert_eq!(tried, [true, false], "the second item was refused");
        Ok(42)
    });
    assert_eq!(stop(nested), Some(ExecutionStop::BudgetExceeded));
    let within = job.run(|ctx| ctx.charge(5, 0).map(|()| 42)).unwrap();
    assert_eq!((within.0, within.1.work_units()), (42, 5));
}

#[test]
fn a_run_whose_callback_swallows_a_cancel_still_refuses() {
    let (_home, session) = editor_under(budget(1_000, 1 << 20));
    let job = session.compute_job(budget(100, 1 << 20)).unwrap();
    let cancel = job.cancellation();
    let swallowed = job.run(|ctx| {
        cancel.cancel();
        let _ignored = ctx.check_stop();
        Ok(42)
    });
    assert_eq!(stop(swallowed), Some(ExecutionStop::Cancelled));
}
