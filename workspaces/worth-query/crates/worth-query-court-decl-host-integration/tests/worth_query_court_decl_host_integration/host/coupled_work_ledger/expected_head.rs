//! Exact-head submission and replay of a coupled edit envelope.
mod discovered_outputs;
mod wire;

use super::{
    close, local_principal, open, outputs, publish, schema, Producer, Program, INHERITING,
    OVERRIDING, SHARED,
};
use std::sync::Barrier;
use worth_foundational::facade::RecordedCommitIdentity;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        application_entry::WorthQueryEditEnvelopeOutcome as Outcome,
        branches::BranchName,
        primary_graph::{
            WorthQueryApplicationCommitDenialKind, WorthQueryApplicationUncommitted,
            WorthQueryRecoveredApplicationCommitReceipt,
        },
        undo::UndoHeadToken,
        WorthQueryHomeOpenDisposition,
    },
    Session,
};

#[test]
fn a_stale_batch_leaves_its_key_available_after_an_atomic_coupled_commit() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    let initial = head(&session);

    let original = publish(
        session.batch().at_head(initial),
        1,
        (SHARED, Some(11)),
        Some(101),
    );
    let Outcome::Committed(original) = original else {
        panic!("the batch at the current head commits: {original:?}");
    };
    assert_eq!(original.stage_count(), 2);
    let current = head(&session);
    assert_eq!(
        current.selected_commit(),
        original
            .receipt()
            .committed_product_publication()
            .composite_commit()
    );
    assert_eq!(current.generation(), initial.generation() + 1);
    assert_state(&session, current, [11, 101]);
    assert!(matches!(
        publish(
            session.batch().at_head(initial),
            1,
            (SHARED, Some(12)),
            Some(101)
        ),
        Outcome::IdempotencyIntentDrift
    ));

    let (stale, ledger) = session.with_work_ledger().record(|session| {
        publish(
            session.batch().at_head(initial),
            2,
            (SHARED, Some(12)),
            Some(102),
        )
    });
    assert_head_moved(stale);
    assert_eq!(ledger.producer_evals::<Producer>(), 0);
    assert_state(&session, current, [11, 101]);
    assert!(matches!(
        publish(
            session.batch().at_head(current),
            2,
            (SHARED, Some(12)),
            Some(102)
        ),
        Outcome::Committed(_)
    ));
    let retried = head(&session);
    assert_eq!(retried.generation(), current.generation() + 1);
    assert_state(&session, retried, [12, 102]);
    recover_original(&session, initial, retried, [12, 102], original.receipt());
}

#[test]
fn a_stale_retry_after_directory_reopen_recovers_the_original_coupled_receipt() {
    let directory = worth_harness::tooling::fixture_path::unique_path("coupled-head-reopen");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(Some(&directory), &clock);
    let (initial, advanced, recovered) = {
        let session = home.local_session(local_principal(), &clock).unwrap();
        let initial = head(&session);
        let original = publish(
            session.batch().at_head(initial),
            1,
            (SHARED, Some(11)),
            Some(101),
        );
        let Outcome::Committed(original) = original else {
            panic!("the original Directory batch commits: {original:?}");
        };
        let after_original = head(&session);
        assert!(matches!(
            publish(
                session.batch().at_head(after_original),
                2,
                (SHARED, Some(12)),
                Some(102)
            ),
            Outcome::Committed(_)
        ));
        let advanced = head(&session);
        let recovered =
            recover_original(&session, initial, advanced, [12, 102], original.receipt());
        (
            initial,
            RecordedCommitIdentity::from(*advanced.selected_commit()),
            recovered,
        )
    };
    close(home);

    let home = open(Some(&directory), &clock);
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    {
        let session = home.local_session(local_principal(), &clock).unwrap();
        let reopened = head(&session);
        assert_eq!(
            RecordedCommitIdentity::from(*reopened.selected_commit()),
            advanced
        );
        assert_eq!(replay(&session, initial), recovered);
        assert_state(&session, reopened, [12, 102]);
    }
    close(home);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn competing_coupled_batches_can_publish_only_one_successor() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let reader = home.local_session(local_principal(), &clock).unwrap();
    assert!(matches!(
        publish(reader.batch(), 1, (SHARED, Some(11)), Some(101)),
        Outcome::Committed(_)
    ));
    let initial = head(&reader);
    let ready = Barrier::new(2);
    let attempts = [(2, Some(12), None), (3, None, Some(103))];
    let [left, right] = std::thread::scope(|threads| {
        let writers = attempts.map(|(key, shared, override_value)| {
            let ready = &ready;
            let home = &home;
            let clock = &clock;
            threads.spawn(move || {
                let writer = home.local_session(local_principal(), clock).unwrap();
                let expected = head(&writer);
                assert_eq!(expected, initial);
                ready.wait();
                publish(
                    writer.batch().at_head(expected),
                    key,
                    (SHARED, shared),
                    override_value,
                )
            })
        });
        writers.map(|writer| writer.join().unwrap())
    });
    let (winner, rejected, loser, expected_outputs) = match (left, right) {
        (Outcome::Committed(winner), denied) => (winner, denied, attempts[1], [12, 101]),
        (denied, Outcome::Committed(winner)) => (winner, denied, attempts[0], [11, 103]),
        both => panic!("one writer must commit: {both:?}"),
    };
    assert_head_moved(rejected);
    let advanced = head(&reader);
    assert_eq!(advanced.generation(), initial.generation() + 1);
    assert_eq!(
        advanced.selected_commit(),
        winner
            .receipt()
            .committed_product_publication()
            .composite_commit()
    );
    assert_state(&reader, advanced, expected_outputs);
    let (key, shared, override_value) = loser;
    assert!(matches!(
        publish(
            reader.batch().at_head(advanced),
            key,
            (SHARED, shared),
            override_value
        ),
        Outcome::Committed(_)
    ));
    assert_state(&reader, head(&reader), [12, 103]);
}

#[test]
fn a_batch_requires_the_head_of_its_target_branch() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let parent = home.local_session(local_principal(), &clock).unwrap();
    let parent_head = head(&parent);
    let branches = parent.branches();
    let origin = branches.observe(parent.branch()).unwrap();
    let name = BranchName::new("alternate").unwrap();
    let child = branches
        .create_branch(parent.branch(), &name, origin.revision())
        .unwrap();
    let child = Session::clone(&parent).on_branch(child.branch());
    let child_head = head(&child);

    assert_head_moved(publish(
        child.batch().at_head(parent_head),
        1,
        (SHARED, Some(11)),
        Some(101),
    ));
    assert_eq!(head(&child), child_head);
    assert!(matches!(
        publish(
            child.batch().at_head(child_head),
            1,
            (SHARED, Some(11)),
            Some(101)
        ),
        Outcome::Committed(_)
    ));
    assert_eq!(head(&parent), parent_head);
    assert_eq!(outputs(&parent), [0, 0]);
    assert_state(&child, head(&child), [11, 101]);
}

pub(super) fn head(session: &Session<'_, Program>) -> UndoHeadToken {
    session
        .snapshot(|snapshot| snapshot.head_token().unwrap().unwrap())
        .unwrap()
}

pub(super) fn assert_head_moved(outcome: Outcome) {
    let Outcome::Uncommitted(WorthQueryApplicationUncommitted::Denied(cause)) = outcome else {
        panic!("expected a stale-head refusal: {outcome:?}");
    };
    assert_eq!(
        cause.kind(),
        WorthQueryApplicationCommitDenialKind::ExpectedHeadMoved
    );
}

fn assert_state(session: &Session<'_, Program>, expected: UndoHeadToken, values: [u64; 2]) {
    session
        .snapshot_at_head(expected, |snapshot| {
            for (owner, value) in [(INHERITING, values[0]), (OVERRIDING, values[1])] {
                let input = snapshot.query(schema::ReadOwner { owner }).unwrap();
                let output = snapshot.query(schema::ReadOutput { owner }).unwrap();
                assert_eq!(input[0].input.value, value);
                assert_eq!(output[0].value, value);
            }
        })
        .unwrap();
}

fn replay(
    session: &Session<'_, Program>,
    initial: UndoHeadToken,
) -> WorthQueryRecoveredApplicationCommitReceipt {
    let (outcome, ledger) = session.with_work_ledger().record(|session| {
        publish(
            session.batch().at_head(initial),
            1,
            (SHARED, Some(11)),
            Some(101),
        )
    });
    let Outcome::RecoveredCommitted(receipt) = outcome else {
        panic!("the keyed retry must recover the original receipt: {outcome:?}");
    };
    assert_eq!(ledger.producer_evals::<Producer>(), 0);
    receipt
}

fn recover_original(
    session: &Session<'_, Program>,
    initial: UndoHeadToken,
    serving: UndoHeadToken,
    values: [u64; 2],
    original: &worth_query_host::facade::primary_graph::WorthQueryApplicationCommitReceipt,
) -> WorthQueryRecoveredApplicationCommitReceipt {
    let receipt = replay(session, initial);
    assert_original_receipt(&receipt, original);
    assert_state(session, serving, values);
    receipt
}

pub(super) fn assert_original_receipt(
    receipt: &WorthQueryRecoveredApplicationCommitReceipt,
    original: &worth_query_host::facade::primary_graph::WorthQueryApplicationCommitReceipt,
) {
    assert_eq!(receipt.commit_reference(), original.commit_reference());
    assert_eq!(
        Some(receipt.outcome_identity()),
        original.outcome_identity()
    );
    assert_eq!(
        receipt.idempotency_key_identity(),
        original.idempotency_binding().key_identity()
    );
    assert_eq!(
        receipt.new_product_head().selected_commit(),
        RecordedCommitIdentity::from(*original.committed_product_publication().composite_commit())
    );
}
