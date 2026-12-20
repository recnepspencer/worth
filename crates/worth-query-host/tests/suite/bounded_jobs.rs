//! A managed compute job spends within the caller's budget narrowed to the
//! home's operator ceiling. Passing it or being cancelled ends the job:
//! the run refuses even when the callback ignored the refused charge, and a
//! checkpoint larger than the byte ceiling is refused before it is read.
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
    let job = session
        .compute_job("clamped", budget(1_000, 1 << 20))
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
    let tight = session.compute_job("tight", budget(2, 8)).unwrap();
    assert_eq!(
        tight.run(|ctx| Ok(ceilings(ctx.work()))).unwrap().0,
        (Some(2), Some(8))
    );
}

#[test]
fn a_run_whose_callback_swallows_a_budget_refusal_still_refuses() {
    let (_home, session) = editor_under(budget(1_000, 1 << 20));
    let job = session
        .compute_job("swallowed", budget(5, 1 << 20))
        .unwrap();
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
    let saved = job.run(|ctx| {
        let _ignored = ctx.charge(10, 0);
        ctx.checkpoint(b"past the budget").map(|_| 42)
    });
    assert_eq!(stop(saved), Some(ExecutionStop::BudgetExceeded));
    assert!(job.checkpointed().unwrap().is_none(), "nothing was saved");
    let within = job.run(|ctx| ctx.charge(5, 0).map(|()| 42)).unwrap();
    assert_eq!((within.0, within.1.work_units()), (42, 5));
}

#[test]
fn a_run_whose_callback_swallows_a_cancel_still_refuses() {
    let (_home, session) = editor_under(budget(1_000, 1 << 20));
    let job = session
        .compute_job("cancelled", budget(100, 1 << 20))
        .unwrap();
    let cancel = job.cancellation();
    let swallowed = job.run(|ctx| {
        cancel.cancel();
        let _ignored = ctx.check_stop();
        Ok(42)
    });
    assert_eq!(stop(swallowed), Some(ExecutionStop::Cancelled));
}

#[test]
fn a_checkpoint_past_the_byte_ceiling_is_refused_before_the_run_starts() {
    let (_home, session) = editor_under(budget(1_000, 1 << 20));
    let state = [7u8; 64];
    let first = session.compute_job("resume", budget(100, 1_000)).unwrap();
    first.run(|ctx| ctx.checkpoint(&state).map(drop)).unwrap();
    let small = session.compute_job("resume", budget(100, 63)).unwrap();
    let mut ran = false;
    let refused = small.run(|_| {
        ran = true;
        Ok(())
    });
    assert!(
        matches!(
            refused,
            Err(Error::Exec(worth_exec::Error::ByteCeilingReached {
                ceiling: 63
            }))
        ),
        "{refused:?}"
    );
    assert!(!ran, "the callback never saw the oversized checkpoint");
    // A checkpoint that fits is charged for the whole run.
    let fits = session.compute_job("resume", budget(100, 100)).unwrap();
    let (held, ledger) = fits.run(|ctx| Ok(ctx.resumed().map(<[u8]>::len))).unwrap();
    assert_eq!((held, ledger.charged_bytes().get()), (Some(64), 64));
    let over = fits.run(|ctx| ctx.charge(0, 37));
    assert_eq!(stop(over), Some(ExecutionStop::BudgetExceeded));
}

#[test]
fn userland_cannot_reach_unbounded_budgets_root_work_or_worker_pools() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/unbounded_budget.rs");
    cases.compile_fail("tests/suite/ui/root_work_doors.rs");
    cases.compile_fail("tests/suite/ui/escaped_budget.rs");
    cases.pass("tests/suite/ui/bounded_job.rs");
}
