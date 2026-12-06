//! Independent owned inputs and two dependent publications over a Directory Home.
mod authored;
mod producer;
mod program;
mod schema;

use authored::PutInput;
use program::{OutputTree, Program};
use schema::{ReadFirst, ReadInput, ReadSecond, Schema};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        application_entry::{WorthQueryEditEnvelopeExecutionDenial, WorthQueryEditEnvelopeOutcome},
        primary_graph::{
            HandlerExecutionDenial, HandlerFailure, WorthQueryApplicationUncommitted,
            WorthQueryInvariantMutationTarget, WorthQueryOperationBodyDenial,
        },
        WorthQueryHomeCloseOptions,
    },
    Session,
};

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;
type Target<E> = WorthQueryInvariantMutationTarget<Schema, E>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

fn revision(session: &Session<'_, Program>) -> u64 {
    session
        .snapshot(|basis| basis.selected_commit().ordinal())
        .unwrap()
}

fn values(session: &Session<'_, Program>, owner: u64) -> [Option<u64>; 3] {
    [
        session
            .query(ReadInput { owner })
            .unwrap()
            .first()
            .map(|row| row.value),
        session
            .query(ReadFirst { owner })
            .unwrap()
            .first()
            .map(|row| row.value),
        session
            .query(ReadSecond { owner })
            .unwrap()
            .first()
            .map(|row| row.value),
    ]
}

#[test]
fn independent_owners_publish_both_outputs_across_cold_directory_reopens() {
    let directory = crate::directory::TestDirectory::new("coupled-publication");
    let clock = WorthQueryAdmissionClock::system();
    let mut expected = [[None; 3]; 2];
    for (ordinal, (owner, key, value)) in [(1, "a", 3), (2, "b", 8), (1, "a", 13), (2, "b", 21)]
        .into_iter()
        .enumerate()
    {
        let home = program::open(directory.path(), &clock);
        let session = home.local_session(program::principal(), &clock).unwrap();
        let before = revision(&session);
        let outcome = publish(&session, ordinal as u64 + 1, owner, key, value);
        assert!(
            matches!(outcome, Ok(WorthQueryEditEnvelopeOutcome::Committed(_))),
            "owner {owner}, revision {before} -> {}: {outcome:?}",
            revision(&session),
        );
        drop(outcome);
        assert_eq!(revision(&session), before + 1);
        expected[(owner - 1) as usize] = [Some(value), Some(value + 10), Some((value + 10) * 2)];
        assert_eq!([values(&session, 1), values(&session, 2)], expected);
        drop(session);
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();
    }
    let home = program::open(directory.path(), &clock);
    let session = home.local_session(program::principal(), &clock).unwrap();
    assert_eq!([values(&session, 1), values(&session, 2)], expected);
    drop(session);
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

fn publish(
    session: &Session<'_, Program>,
    request_key: u64,
    owner: u64,
    key: &str,
    value: u64,
) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial> {
    session
        .batch()
        .ordered()
        .run(request_key, |draft| {
            draft.push_stage::<OutputTree, _>(PutInput {
                owner,
                key: key.to_owned(),
                value,
            });
            Ok::<(), std::convert::Infallible>(())
        })
        .map(Result::unwrap)
}

#[test]
fn a_cold_coupled_commit_returns_original_preparation_custody_when_stopped() {
    check_preparation_stop(true);
}

#[test]
fn a_live_coupled_commit_returns_original_preparation_custody_when_stopped() {
    check_preparation_stop(false);
}

fn check_preparation_stop(reopen: bool) {
    use std::num::NonZeroUsize;
    use worth_foundational::facade::ExecutionBudget;
    use worth_query_host::facade::primary_graph::WorthQueryProductPreparationStage;

    let directory = crate::directory::TestDirectory::new(if reopen {
        "coupled-stop-cold"
    } else {
        "coupled-stop-live"
    });
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open(directory.path(), &clock);
    let session = home.local_session(program::principal(), &clock).unwrap();
    let first = publish(&session, 1, 1, "a", 8);
    assert!(
        matches!(first, Ok(WorthQueryEditEnvelopeOutcome::Committed(_))),
        "{first:?}"
    );
    drop(first);
    let head = revision(&session);
    drop(session);

    let home = if reopen {
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();
        program::open(directory.path(), &clock)
    } else {
        home
    };
    let session = home.local_session(program::principal(), &clock).unwrap();
    // Fund candidate assembly and the durable open, then exhaust work before
    // the World publication moves the head.
    let bounded =
        session
            .clone()
            .with_budget(ExecutionBudget::new(NonZeroUsize::MIN, None, Some(240_000)));
    let outcome = publish(&bounded, 2, 2, "b", 9);
    assert_eq!(
        revision(&session),
        head,
        "the stopped candidate has no published effects"
    );
    let Ok(WorthQueryEditEnvelopeOutcome::Uncommitted(
        WorthQueryApplicationUncommitted::ProductPreparationPending(pending),
    )) = outcome
    else {
        panic!("the original preparation must be returned: {outcome:?}");
    };
    assert!(
        matches!(
            pending.stage(),
            WorthQueryProductPreparationStage::PreparingNative
                | WorthQueryProductPreparationStage::PreparingQueryCandidate
        ),
        "{pending:?}"
    );
    let replay = publish(&session, 2, 2, "b", 9);
    let Ok(WorthQueryEditEnvelopeOutcome::Uncommitted(
        WorthQueryApplicationUncommitted::ProductPreparationPending(duplicate),
    )) = replay
    else {
        panic!("the original key must resolve to preparation custody: {replay:?}");
    };
    assert_eq!(duplicate.record_handle(), pending.record_handle());
    assert_eq!(revision(&session), head);
    assert_eq!(values(&session, 1), [Some(8), Some(18), Some(36)]);
    assert_eq!(values(&session, 2), [None; 3]);
}
