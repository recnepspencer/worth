use worth_foundational::facade::RecordedCommitIdentity;
use worth_harness::tooling::fixture_path::unique_path;
use worth_query_host::{facade::WorthQuerySessionRunDenial as Denial, Session};

use super::{program::Program, put, Directory, ReadBytes, ENTRY};

#[test]
fn caller_key_replays_original_receipt_without_advancing_live_or_reopened_head() {
    let path = unique_path("directory-caller-key");
    let directory = Directory::open(&path, true).unwrap();
    let session = directory.session();
    let key = 41;
    let original = session.run_with_key(put(b"first"), &key).unwrap();
    let revision = *original.revision();
    let recorded_revision = RecordedCommitIdentity::from(revision);
    let commit = original.receipt().commit_reference().clone();
    let outcome = original.receipt().outcome_identity().unwrap();
    let replayed = match session.run_with_key(put(b"first"), &key) {
        Err(Denial::AlreadyCommitted(receipt)) => {
            assert_eq!(receipt.commit_reference(), &commit);
            assert_eq!(receipt.outcome_identity(), Some(outcome));
            None
        }
        Err(Denial::RecoveredCommitted(receipt)) => {
            assert_eq!(receipt.commit_reference(), &commit);
            assert_eq!(receipt.outcome_identity(), outcome);
            Some(receipt)
        }
        other => panic!("same live key must return its original receipt: {other:?}"),
    };
    assert!(matches!(
        session.run_with_key(put(b"conflict"), &key),
        Err(Denial::IdempotencyIntentDrift)
    ));
    assert_head(&session, recorded_revision, b"first");

    drop(original);
    drop(session);
    directory.close();

    let directory = Directory::open(&path, false).unwrap();
    let session = directory.session();
    let Err(Denial::RecoveredCommitted(receipt)) = session.run_with_key(put(b"first"), &key) else {
        panic!("cold retry must return the durable original receipt");
    };
    assert_eq!(receipt.commit_reference(), &commit);
    assert_eq!(receipt.outcome_identity(), outcome);
    if let Some(replayed) = replayed {
        assert_eq!(receipt, replayed);
    }
    assert!(matches!(
        session.run_with_key(put(b"conflict"), &key),
        Err(Denial::IdempotencyIntentDrift)
    ));
    assert_head(&session, recorded_revision, b"first");

    let next = session.run_with_key(put(b"second"), &(key + 1)).unwrap();
    assert_ne!(next.receipt().commit_reference(), &commit);
    assert_head(&session, (*next.revision()).into(), b"second");
    drop(next);
    drop(session);
    directory.close();
}

fn assert_head(session: &Session<'_, Program>, revision: RecordedCommitIdentity, bytes: &[u8]) {
    let pin = session.pin_snapshot().unwrap();
    assert_eq!(
        RecordedCommitIdentity::from(*pin.selected_commit()),
        revision
    );
    assert_eq!(
        pin.read::<ReadBytes>(&ENTRY, &()).unwrap().as_slice(),
        bytes
    );
}
