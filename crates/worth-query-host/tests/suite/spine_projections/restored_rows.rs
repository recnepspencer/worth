//! A row a merge restores, by resolving its modify/delete conflict toward
//! the side that kept it, takes its key from the fields restored: the key
//! is settled with every other key the merge moves, so a key another row
//! gives up in the same merge never collides with it.

use worth_query_host::{ConflictKind, Resolutions, Side};

use super::{edit, fork, insert, is_unique_refusal, on, slate, slot, Slot};

fn keyed(a: i64, b: i64, title: &str) -> Slot {
    Slot {
        a: Some(a),
        b: Some(b),
        ..slot(0, 1, title, "keyed")
    }
}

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
    let review = (session.branches())
        .preview_merge(feature, &Resolutions::new())
        .unwrap();
    let mut keep = Resolutions::new();
    for conflict in review.conflicts() {
        assert_eq!(conflict.kind(), ConflictKind::ModifyDelete);
        keep.choose(conflict, Side::Source);
    }
    assert!(!review.conflicts().is_empty());
    let review = session.branches().preview_merge(feature, &keep).unwrap();
    assert_eq!(review.conflicts(), []);
    (session.branches())
        .merge_branch(feature, &keep, Some(review.digest()), None)
        .unwrap();
    let pinned = session.pin().unwrap();
    let key = |row: worth_query_decl::EntityRef<Slot>| {
        let row = pinned.row(row).unwrap();
        (row.a, row.b)
    };
    assert_eq!(key(first), (Some(1), Some(1)));
    assert_eq!(key(second), (Some(3), Some(1)));
    for (a, b) in [(1, 1), (3, 1)] {
        let refused = edit(&session, |w| w.insert(keyed(a, b, "twin"))).unwrap_err();
        assert!(is_unique_refusal(&refused), "({a}, {b}): {refused}");
    }
}
