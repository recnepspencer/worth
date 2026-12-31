//! A row a merge restores, by resolving its modify/delete conflict toward
//! the side that kept it, takes its key from the fields restored: the key
//! is settled with every other key the merge moves, so a key another row
//! gives up in the same merge never collides with it.

use super::{
    edit, fork, insert, insert_slot_op, is_unique_refusal, keyed, on, slate, SlateOp, Slot,
};
use worth_query_host::{Side, SnapshotRead};

#[test]
fn a_restored_row_reclaims_a_key_another_row_gives_up_in_the_same_merge() {
    let (_home, session) = slate();
    let first = insert(&session, keyed(1, 1, "first"));
    let second = insert(&session, keyed(1, 2, "second"));
    let feature = fork(&session);
    on(&session, feature, || {
        edit(
            &session,
            vec![
                SlateOp::SetSlotTitle {
                    row: first,
                    value: super::text("kept"),
                },
                SlateOp::SetSlotA {
                    row: second,
                    value: Some(3),
                },
            ],
        )
        .unwrap();
    });
    // `MAIN` deletes `first` and gives `second` the key it held.
    edit(
        &session,
        vec![
            SlateOp::DeleteSlot { row: first },
            SlateOp::SetSlotB {
                row: second,
                value: Some(1),
            },
        ],
    )
    .unwrap();
    let review = (session.branches())
        .review(worth_query_host::ReviewTarget::Merge(feature))
        .unwrap();
    let mut keep = review.clone_merge().unwrap();
    for conflict in review.conflicts() {
        assert!(matches!(
            conflict,
            worth_query_host::Conflict::Delete { .. }
        ));
    }
    for conflict in review
        .conflicts()
        .iter()
        .filter(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
    {
        keep.resolve(conflict, Side::Source).unwrap();
    }
    assert!(!review.conflicts().is_empty());
    let review = {
        let mut _r = keep.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    assert_eq!(review.conflicts(), []);
    (session.branches())
        .ref_transaction()
        .unwrap()
        .land(review, None)
        .unwrap();
    let pinned = session.pin().unwrap();
    let key = |row: worth_query_decl::EntityRef<Slot>| {
        let row = pinned.view(row).unwrap();
        (row.a, row.b)
    };
    assert_eq!(key(first), (Some(1), Some(1)));
    assert_eq!(key(second), (Some(3), Some(1)));
    for (a, b) in [(1, 1), (3, 1)] {
        let refused = edit(&session, vec![insert_slot_op(keyed(a, b, "twin"))]).unwrap_err();
        assert!(is_unique_refusal(&refused), "({a}, {b}): {refused}");
    }
    // The key `second` gave up is free again.
    edit(&session, vec![insert_slot_op(keyed(1, 2, "freed"))]).unwrap();
}

#[test]
fn restored_claims_survive_review_reopen_and_refuse_a_reused_key() {
    use worth_query_open::RamDisk;
    for reuse in [false, true] {
        let disk = RamDisk::new();
        let (home, session) = super::slate_on(&disk, "merger");
        let row = insert(&session, keyed(1, 2, "first"));
        let feature = fork(&session);
        on(&session, feature, || {
            edit(
                &session,
                vec![SlateOp::SetSlotTitle {
                    row,
                    value: super::text("edited"),
                }],
            )
            .unwrap();
        });
        edit(&session, vec![SlateOp::DeleteSlot { row }]).unwrap();
        if reuse {
            insert(&session, keyed(1, 2, "replacement"));
        }
        let review = session
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(feature))
            .unwrap();
        let mut choices = review.clone_merge().unwrap();
        choices
            .resolve(
                review
                    .conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
                    .unwrap(),
                worth_query_host::Side::Source,
            )
            .unwrap();
        let branches = session.branches();
        if reuse {
            let before = session.pin().unwrap().commit();
            let err = branches
                .ref_transaction()
                .unwrap()
                .land(choices.clone_merge().unwrap(), None)
                .unwrap_err();
            assert!(is_unique_refusal(&err), "{err:?}");
            assert_eq!(session.pin().unwrap().commit(), before);
            continue;
        }
        let digest = {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        }
        .digest()
        .unwrap();
        let _ = branches.save_merge_review_choices(&choices).unwrap();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        let who = session.principal();
        drop((session, home));
        let config = worth_query_open::HomeConfig::new(
            super::HOME,
            super::clock(),
            worth_query_open::CursorKey::new([7; 32]),
        );
        let (home, _) = worth_query_open::HomeBuilder::<super::Slate>::new(
            worth_query_open::RamMedia::new(&disk),
            config,
        )
        .open()
        .unwrap();
        let session = home.session(who).unwrap();
        let branches = session.branches();
        let draft = branches.resume_merge_review(feature).unwrap().unwrap();
        let (saved, seal) = (draft.clone_merge().unwrap(), draft.digest().unwrap());
        assert_eq!(seal, digest);
        assert_eq!(
            {
                let mut _r = saved.clone_merge().unwrap();
                _r.refresh().unwrap();
                _r
            }
            .digest()
            .unwrap(),
            digest
        );
        branches
            .ref_transaction()
            .unwrap()
            .land(saved.clone_merge().unwrap(), None)
            .unwrap();
        let restored = session.pin().unwrap().view(row).unwrap();
        assert_eq!(
            (restored.title, restored.body),
            (super::text("edited"), super::text("keyed"))
        );
    }
}
