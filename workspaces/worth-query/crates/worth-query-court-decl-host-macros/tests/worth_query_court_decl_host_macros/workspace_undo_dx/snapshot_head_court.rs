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
        let borrowed = session.pin_snapshot_at_head(expected).unwrap();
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
            session.pin_snapshot_at_head(expected),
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
        let owned_snapshot = counsel.clone().into_owned().pin_snapshot().unwrap();
        assert!(matches!(
            owned_snapshot.head_token(),
            Err(UndoDenial::Unauthorized)
        ));
        let denial = counsel
            .snapshot_at_head(expected, |_| panic!("unauthorized callback ran"))
            .unwrap_err();
        use worth_query_host::facade::{WorthQueryRefusalCategory, WorthQueryUserFacingRefusal};
        assert!(matches!(
            denial,
            WorthQuerySnapshotAtHeadDenial::Disclosure(UndoDenial::Unauthorized)
        ));
        assert_eq!(
            denial.refusal_category(),
            WorthQueryRefusalCategory::PermissionDenied
        );
        assert!(!denial.user_message().contains("undo"));
        drop(snapshot);
        drop(owned_snapshot);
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

#[test]
fn warm_point_reads_keep_both_pinned_commits_across_undo_and_redo() {
    on_each_medium("point-read-undo-redo", |desk| {
        desk.labelled("Receive one", "bolt", Edit::Receive(1));
        let session = desk.session();
        let base = session.pin_snapshot().unwrap();

        desk.labelled("Receive ten", "bolt", Edit::Receive(10));
        let tip = session.pin_snapshot().unwrap();
        assert_ne!(base.selected_commit(), tip.selected_commit());

        let item = || ReadItem { sku: "bolt".into() };
        for expected_live in [111, 101, 111] {
            if expected_live == 101 {
                desk.undone();
            } else if desk.cursor().can_redo {
                desk.redone();
            }
            assert_eq!(session.query(item()).unwrap()[0].on_hand, expected_live);
            assert_eq!(base.query(item()).unwrap()[0].on_hand, 101);
            assert_eq!(tip.query(item()).unwrap()[0].on_hand, 111);
        }
    });
}

#[test]
fn warm_point_read_selects_the_new_occurrence_of_a_reused_branch_name() {
    use worth_query_host::facade::branches::BranchName;

    on_each_medium("point-read-branch-occurrence", |desk| {
        desk.labelled("Receive one", "bolt", Edit::Receive(1));
        let main = desk.home.active_branch();
        let root = desk.session();
        let branches = root.branches();
        let name = BranchName::new("point-read-branch").unwrap();
        let fork = || {
            let head = branches.observe(main).unwrap();
            branches
                .create_branch(main, &name, head.revision())
                .unwrap()
                .branch()
        };

        let original = fork();
        let retired_session = desk.session().on_branch(original);
        let item = || ReadItem { sku: "bolt".into() };
        for _ in 0..2 {
            assert_eq!(retired_session.query(item()).unwrap()[0].on_hand, 101);
        }

        branches.delete_branch(&name).unwrap();
        desk.labelled("Receive twenty", "bolt", Edit::Receive(20));
        let replacement = fork();
        assert_ne!(original, replacement);
        let replacement_session = desk.session().on_branch(replacement);
        assert_eq!(replacement_session.query(item()).unwrap()[0].on_hand, 121);
        assert!(retired_session.query(item()).is_err());
        branches.delete_branch(&name).unwrap();
    });
}
