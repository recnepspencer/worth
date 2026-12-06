use super::{
    expected_head::{assert_head_moved, assert_original_receipt, head},
    gesture::with_media,
    schema::{ReadOutput, ReadOwner},
    *,
};
mod foreign_publication;
mod gesture_replay;

use std::{num::NonZeroUsize, path::Path};
use worth_foundational::facade::RecordedCommitIdentity;
use worth_query_host::facade::{
    application_entry::{
        WorthQueryApplicationHistorySelectionDenial, WorthQueryEditEnvelopeOutcome as Outcome,
    },
    audit::WorthQuerySessionHistoricalSnapshotDenial,
    diagnostics::TransactionTapConfig,
    primary_graph::WorthQueryRecoveredApplicationCommitReceipt as Original,
    ExpectedHeadToken, WorthQueryHomeOpenDisposition, WorthQuerySessionRunDenial as RunDenial,
};

fn direct_input(value: u64) -> super::direct_input::DirectInput {
    super::direct_input::DirectInput {
        input: SHARED,
        value,
    }
}

fn transport(token: ExpectedHeadToken) -> ExpectedHeadToken {
    match token.to_opaque_string() {
        Some(wire) => ExpectedHeadToken::parse_opaque_string(&wire).unwrap(),
        None => token,
    }
}

#[test]
fn direct_and_coupled_receipts_survive_two_workspace_adoptions() {
    with_media("workspace-receipt-continuity", |path| {
        let clock = WorthQueryAdmissionClock::system();
        let home = open(path, &clock);
        let (initial, root_original) = commit_on_root(&home, &clock);
        let (gesture_head, gesture_original) = commit_and_adopt(&home, &clock, 2, 12);
        for token in [initial, gesture_head] {
            assert_eq!(token.to_opaque_string().is_some(), path.is_some());
        }
        {
            let session = home.local_session(local_principal(), &clock).unwrap();
            assert_eq!(retry_single(&session, None), root_original);
        }
        commit_and_adopt(&home, &clock, 3, 13);
        let home = reopen(home, path, &clock);

        let tap = home
            .diagnostics()
            .subscribe_transactions(TransactionTapConfig::bounded(16).unwrap(), || {})
            .unwrap();
        let session = home.local_session(local_principal(), &clock).unwrap();
        let serving = head(&session);
        let expected: RecordedCommitIdentity = (*serving.selected_commit()).into();
        assert_ne!(root_original.new_product_head().selected_commit(), expected);
        assert_ne!(
            gesture_original.new_product_head().selected_commit(),
            expected
        );
        let (root, work) = session.with_work_ledger().record(|session| {
            assert_eq!(retry_single(session, None), root_original);
            retry_single(session, Some(initial))
        });
        assert_eq!(work.producer_evals::<Producer>(), 0);
        assert_eq!(root, root_original);
        assert!(matches!(
            session.snapshot_at_original_receipt(&root, NonZeroUsize::MIN),
            Err(WorthQuerySessionHistoricalSnapshotDenial::History(
                WorthQueryApplicationHistorySelectionDenial::CommitUnavailable,
            )),
        ));
        let root_snapshot = session
            .snapshot_at_original_receipt(&root, NonZeroUsize::new(16).unwrap())
            .unwrap();
        assert_eq!(
            RecordedCommitIdentity::from(*root_snapshot.selected_commit()),
            root.new_product_head().selected_commit(),
        );
        let input = root_snapshot
            .query(ReadOwner { owner: INHERITING })
            .unwrap();
        assert_eq!(input[0].input.value, 11);

        let (gesture, work) = session.with_work_ledger().record(|session| {
            assert_eq!(
                recovered_batch(publish(session.batch(), 2, (SHARED, Some(12)), Some(101))),
                gesture_original
            );
            recovered_batch(publish(
                session.batch().at_head(gesture_head),
                2,
                (SHARED, Some(12)),
                Some(101),
            ))
        });
        assert_eq!(work.producer_evals::<Producer>(), 0);
        assert_eq!(gesture, gesture_original);
        let gesture_snapshot = session
            .snapshot_at_original_receipt(&gesture, NonZeroUsize::new(16).unwrap())
            .unwrap();
        assert_eq!(
            RecordedCommitIdentity::from(*gesture_snapshot.selected_commit()),
            gesture.new_product_head().selected_commit(),
        );
        let output = gesture_snapshot
            .query(ReadOutput { owner: INHERITING })
            .unwrap();
        assert_eq!(output[0].value, 12);

        assert_eq!(head(&session), serving);
        assert_eq!(outputs(&session), [13, 101]);
        assert!(tap.drain_since(0).events.is_empty());
        drop((root_snapshot, gesture_snapshot));
        drop((session, tap));
        close(home);
    });
}

#[test]
fn adoption_preserves_intent_and_fresh_key_head_refusals() {
    with_media("workspace-receipt-refusals", |path| {
        let clock = WorthQueryAdmissionClock::system();
        let home = open(path, &clock);
        let (initial, _) = commit_on_root(&home, &clock);
        let (gesture_head, _) = commit_and_adopt(&home, &clock, 2, 12);
        let home = reopen(home, path, &clock);
        let session = home.local_session(local_principal(), &clock).unwrap();
        let serving = head(&session);
        let ((), work) = session.with_work_ledger().record(|session| {
            let changed = session.run_with_key_at_head(direct_input(90), &1, initial);
            assert!(
                matches!(changed, Err(RunDenial::IdempotencyIntentDrift)),
                "{changed:?}"
            );
            assert!(matches!(
                publish(
                    session.batch().at_head(gesture_head),
                    2,
                    (SHARED, Some(90)),
                    Some(101)
                ),
                Outcome::IdempotencyIntentDrift
            ));
            let stale = session.run_with_key_at_head(direct_input(92), &3, initial);
            assert!(matches!(stale, Err(RunDenial::HeadMoved)), "{stale:?}");
            assert_head_moved(publish(
                session.batch().at_head(initial),
                4,
                (SHARED, Some(94)),
                Some(101),
            ));
        });
        assert_eq!(work.producer_evals::<Producer>(), 0);
        assert_eq!(head(&session), serving);
        assert_eq!(outputs(&session), [12, 101]);

        session
            .run_with_key_at_head(direct_input(92), &3, serving)
            .unwrap();
        let fresh = publish(
            session.batch().at_head(head(&session)),
            4,
            (SHARED, Some(94)),
            Some(101),
        );
        assert!(matches!(fresh, Outcome::Committed(_)), "{fresh:?}");
        assert_eq!(outputs(&session), [94, 101]);
        drop((fresh, session));
        close(home);
    });
}

fn commit_on_root(
    home: &Home<Program>,
    clock: &WorthQueryAdmissionClock,
) -> (ExpectedHeadToken, Original) {
    let session = home.local_session(local_principal(), clock).unwrap();
    let initial = transport(head(&session).expected_head());
    let committed = session
        .run_with_key_at_head(direct_input(11), &1, initial)
        .unwrap();
    let original = retry_single(&session, Some(initial));
    assert_original_receipt(&original, committed.receipt());
    (initial, original)
}

fn retry_single(session: &Session<'_, Program>, expected: Option<ExpectedHeadToken>) -> Original {
    let retry = match expected {
        Some(expected) => session.run_with_key_at_head(direct_input(11), &1, expected),
        None => session.run_with_key(direct_input(11), &1),
    };
    let Err(RunDenial::RecoveredCommitted(receipt)) = retry else {
        panic!("the original root receipt must recover: {retry:?}");
    };
    receipt
}

fn commit_and_adopt(
    home: &Home<Program>,
    clock: &WorthQueryAdmissionClock,
    key: u64,
    value: u64,
) -> (ExpectedHeadToken, Original) {
    let session = home.local_session(local_principal(), clock).unwrap();
    adopt_from(session, key, value)
}

fn adopt_from(
    session: Session<'_, Program>,
    key: u64,
    value: u64,
) -> (ExpectedHeadToken, Original) {
    let owner = session.into_owned();
    let gesture = owner.begin_gesture("Change inputs").unwrap();
    let recorded = gesture.with_session(|session| {
        let expected = transport(head(session).expected_head());
        let result = publish(
            session.batch().at_head(expected),
            key,
            (SHARED, Some(value)),
            Some(101),
        );
        let Outcome::Committed(committed) = result else {
            panic!("the gesture batch must commit: {result:?}");
        };
        let original = recovered_batch(publish(
            session.batch(),
            key,
            (SHARED, Some(value)),
            Some(101),
        ));
        assert_original_receipt(&original, committed.receipt());
        (expected, original)
    });
    let worth_query_host::facade::WorkspaceGestureAdoption::AdoptedWithPin { receipt, snapshot } =
        gesture
            .adopt_and_pin()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"))
    else {
        panic!("the adopted revision pins");
    };
    assert_eq!(snapshot.selected_commit(), &receipt.commit);
    recorded
}

fn recovered_batch(outcome: Outcome) -> Original {
    let Outcome::RecoveredCommitted(receipt) = outcome else {
        panic!("the original coupled receipt must recover: {outcome:?}");
    };
    receipt
}

fn reopen(
    home: Home<Program>,
    path: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
) -> Home<Program> {
    if let Some(path) = path {
        close(home);
        let home = open(Some(path), clock);
        assert_eq!(
            home.open_disposition(),
            WorthQueryHomeOpenDisposition::Opened
        );
        home
    } else {
        home
    }
}
