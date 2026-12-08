//! `fork_join` answers what running left then right serially answers.
use worth_exec::{CancellationToken, ChargedBytes, Error, ExecutionBudget, Work};

use crate::{policies, Failure};

#[test]
fn both_sides_run_and_their_charges_are_summed() {
    for policy in policies() {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let joined = work.fork_join(
            |work| work.charge(3, ChargedBytes::ZERO).map(|()| "left"),
            |work| work.charge(4, ChargedBytes::ZERO).map(|()| 4),
        );
        assert_eq!(joined, Ok(("left", 4)));
        assert_eq!(work.ledger().work_units(), 7);
    }
}

#[test]
fn a_right_side_admitted_only_in_parallel_is_refused_as_in_serial() {
    for policy in policies() {
        let work = Work::new(
            policy,
            ExecutionBudget::new(Some(100), None),
            CancellationToken::never(),
        );
        let joined = work.fork_join(
            |work| work.charge(60, ChargedBytes::ZERO),
            |work| work.charge(50, ChargedBytes::ZERO),
        );
        assert_eq!(
            joined,
            Err(Error::WorkCeilingReached { ceiling: 100 }),
            "{policy:?}"
        );
        assert_eq!(work.ledger().work_units(), 60);
    }
}

#[test]
fn a_failing_left_side_decides_and_the_right_side_spends_nothing() {
    for policy in policies() {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let joined: Result<((), ()), Failure> = work.fork_join(
            |work| {
                work.charge(2, ChargedBytes::ZERO)?;
                Err(Failure::Item(0))
            },
            |work| {
                work.charge(5, ChargedBytes::ZERO)?;
                Err(Failure::Item(1))
            },
        );
        assert_eq!(joined, Err(Failure::Item(0)), "{policy:?}");
        assert_eq!(work.ledger().work_units(), 2);
    }
}

#[test]
fn nested_forks_divide_the_request_workers_instead_of_multiplying_them() {
    let workers = |work: &Work| Ok::<_, Error>(work.policy().max_workers().get());
    for (policy, sides) in policies().into_iter().zip([(1, 1), (1, 1), (2, 1), (4, 4)]) {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        assert_eq!(work.fork_join(workers, workers), Ok(sides), "{policy:?}");
        let nested = work.fork_join(|work| work.fork_join(workers, workers), workers);
        let inner = if sides.0 == 4 { (2, 2) } else { (1, 1) };
        assert_eq!(nested, Ok((inner, sides.1)), "{policy:?}");
    }
}
