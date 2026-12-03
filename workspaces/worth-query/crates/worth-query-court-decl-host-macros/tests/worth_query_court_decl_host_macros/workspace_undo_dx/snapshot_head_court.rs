//! Same-basis snapshots with the exact head the toolbar last observed.
use worth_query_host::facade::{
    WorthQueryHomeRetirement, WorthQueryOwnedSessionDenial, WorthQuerySnapshotAtHeadDenial,
    DEFAULT_HOST_EXECUTION_POLICY,
};

use super::*;

#[test]
fn a_pinned_snapshot_keeps_its_head_across_another_sessions_commit() {
    on_each_medium("snapshot-head", |desk| {
        desk.labelled("Base", "bolt", Edit::Receive(1));
        desk.labelled("Edit", "bolt", Edit::Receive(10));
        let studio = desk.session().into_owned();
        let undone = desk.undone();
        let expected = undone.cursor.head;
        assert_eq!(expected, undone.current_head);

        let session = desk.session();
        let read = || ReadItem { sku: "bolt".into() };
        let borrowed = session.snapshot_at_head(expected).unwrap();
        let editor = desk.session().into_owned();
        studio
            .snapshot_at_head(expected, |snapshot| {
                assert_eq!(snapshot.head_token().unwrap(), Some(expected));
                std::thread::scope(|scope| {
                    scope
                        .spawn(move || {
                            editor
                                .with_session(|session| {
                                    session.run(stock_edit("bolt", Edit::Receive(20)))
                                })
                                .unwrap()
                                .unwrap();
                        })
                        .join()
                        .unwrap();
                });
                assert_eq!(snapshot.head_token().unwrap(), Some(expected));
                assert_eq!(snapshot.query(read()).unwrap()[0].on_hand, 101);
            })
            .unwrap();
        assert_eq!(borrowed.head_token().unwrap(), Some(expected));
        assert_eq!(borrowed.query(read()).unwrap()[0].on_hand, 101);
        assert_eq!(session.query(read()).unwrap()[0].on_hand, 121);
        let actual = desk.cursor().head;
        assert!(matches!(
            studio.snapshot_at_head(expected, |_| panic!("stale snapshot ran its callback")),
            Err(WorthQueryOwnedSessionDenial::Denied(
                WorthQuerySnapshotAtHeadDenial::HeadMoved { expected: left, actual: right },
            )) if left == expected && right == actual
        ));

        // Return to the same immutable commit at a new reference generation.
        // A commit- or data-only comparison would incorrectly admit this pin.
        let returned = desk.undone().cursor.head;
        assert_eq!(returned.selected_commit(), borrowed.selected_commit());
        assert_ne!(returned.generation(), expected.generation());
        assert!(matches!(
            session.snapshot_at_head(expected),
            Err(WorthQuerySnapshotAtHeadDenial::HeadMoved { actual, .. }) if actual == returned
        ));
        studio
            .snapshot(|snapshot| {
                assert_eq!(snapshot.head_token().unwrap(), Some(returned));
            })
            .unwrap();
    });
}

#[test]
fn head_tokens_require_branch_disclosure_and_owned_calls_refuse_after_close() {
    on_each_medium("snapshot-head-disclosure", |desk| {
        let expected = desk.cursor().head;
        let counsel = desk.session_of("counsel");
        let snapshot = counsel.pin_snapshot().unwrap();
        assert!(matches!(
            snapshot.head_token(),
            Err(UndoDenial::Unauthorized)
        ));
        assert!(matches!(
            counsel.snapshot_at_head(expected),
            Err(WorthQuerySnapshotAtHeadDenial::Disclosure(
                UndoDenial::Unauthorized
            ))
        ));
        drop(snapshot);
        drop(counsel);

        let owned = desk.session().into_owned();
        WorthQueryHomeRetirement::new(desk.home)
            .try_retire(DEFAULT_HOST_EXECUTION_POLICY)
            .map_err(|(_, stop)| stop)
            .unwrap();
        assert!(matches!(
            owned.snapshot_at_head(expected, |_| panic!("closed Home called the reader")),
            Err(WorthQueryOwnedSessionDenial::HomeClosed)
        ));
    });
}
