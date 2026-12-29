//! A row a merge restores, by resolving its modify/delete conflict toward
//! the side that kept it, takes its key from the fields restored: the key
//! is settled with every other key the merge moves, so a key another row
//! gives up in the same merge never collides with it.

use worth_query_host::{ConflictKind, Side};

use super::{edit, fork, insert, is_unique_refusal, keyed, on, slate, Slot};

#[test]
fn a_restored_row_reclaims_a_key_another_row_gives_up_in_the_same_merge() {
    let (_home, session) = slate();
    let first = insert(&session, keyed(1, 1, "first"));
    let second = insert(&session, keyed(1, 2, "second"));
    let feature = fork(&session);
    on(&session, feature, || {
        edit(&session, |w| {
            w.set(first, Slot::TITLE, super::text("kept"))?;
            w.set(second, Slot::A, Some(3))
        })
        .unwrap();
    });
    // `MAIN` deletes `first` and gives `second` the key it held.
    edit(&session, |w| {
        w.delete(first)?;
        w.set(second, Slot::B, Some(1))
    })
    .unwrap();
    let review = (session.branches()).preview_merge(feature, None).unwrap();
    let mut keep = review.resolutions();
    for conflict in review.conflicts() {
        assert_eq!(conflict.kind(), ConflictKind::ModifyDelete);
    }
    for conflict in review.lifecycle_conflicts() {
        review
            .choose_lifecycle(&mut keep, conflict, Side::Source)
            .unwrap();
    }
    assert!(!review.conflicts().is_empty());
    let review = session
        .branches()
        .preview_merge(feature, Some(&keep))
        .unwrap();
    assert_eq!(review.conflicts(), []);
    (session.branches())
        .merge_branch(feature, Some(&keep), Some(review.digest()), None)
        .unwrap();
    let pinned = session.pin().unwrap();
    let key = |row: worth_query_decl::EntityRef<Slot>| {
        let row = pinned.view(row).unwrap();
        (row.a, row.b)
    };
    assert_eq!(key(first), (Some(1), Some(1)));
    assert_eq!(key(second), (Some(3), Some(1)));
    for (a, b) in [(1, 1), (3, 1)] {
        let refused = edit(&session, |w| w.insert(keyed(a, b, "twin"))).unwrap_err();
        assert!(is_unique_refusal(&refused), "({a}, {b}): {refused}");
    }
    // The key `second` gave up is free again.
    edit(&session, |w| w.insert(keyed(1, 2, "freed"))).unwrap();
}

#[test]
fn restored_claims_survive_review_reopen_and_refuse_a_reused_key() {
    use worth_query_host::RamDisk;
    for reuse in [false, true] {
        let disk = RamDisk::new();
        let (home, session) = super::slate_on(&disk, "merger");
        let row = insert(&session, keyed(1, 2, "first"));
        let feature = fork(&session);
        on(&session, feature, || {
            edit(&session, |w| w.set(row, Slot::TITLE, super::text("edited"))).unwrap();
        });
        edit(&session, |w| w.delete(row)).unwrap();
        if reuse {
            insert(&session, keyed(1, 2, "replacement"));
        }
        let review = session.branches().preview_merge(feature, None).unwrap();
        let mut choices = review.resolutions();
        review
            .choose_lifecycle(
                &mut choices,
                &review.lifecycle_conflicts()[0],
                worth_query_host::Side::Source,
            )
            .unwrap();
        let branches = session.branches();
        if reuse {
            let before = session.pin().unwrap().commit();
            let err = branches
                .merge_branch(feature, Some(&choices), None, None)
                .unwrap_err();
            assert!(is_unique_refusal(&err), "{err:?}");
            assert_eq!(session.pin().unwrap().commit(), before);
            continue;
        }
        let digest = branches
            .preview_merge(feature, Some(&choices))
            .unwrap()
            .digest();
        branches
            .save_merge_review_choices(feature, &choices, digest)
            .unwrap();
        home.checkpoint().unwrap();
        let who = session.principal();
        drop((session, home));
        let config = worth_query_host::HomeConfig::new(
            super::HOME,
            super::clock(),
            worth_query_host::CursorKey::new([7; 32]),
        );
        let (home, _) = worth_query_host::Home::<super::Slate>::open(
            worth_query_host::RamMedia::new(&disk),
            config,
        )
        .unwrap();
        let session = home.session(who).unwrap();
        let branches = session.branches();
        let draft = branches.resume_merge_review(feature).unwrap().unwrap();
        let (saved, seal) = (draft.resolutions(), draft.digest());
        assert_eq!(seal, digest);
        assert_eq!(
            branches
                .preview_merge(feature, Some(&saved))
                .unwrap()
                .digest(),
            digest
        );
        branches
            .merge_branch(feature, Some(&saved), Some(seal), None)
            .unwrap();
        let restored = session.pin().unwrap().view(row).unwrap();
        assert_eq!(
            (restored.title, restored.body),
            (super::text("edited"), super::text("keyed"))
        );
    }
}
