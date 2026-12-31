//! A composite unique key is claimed from the fields a merge lands: two
//! branches that each fill one part of an empty key merge into a claimed
//! key, and a merge that would give two rows one key is refused.

use super::{
    edit, fork, insert, insert_slot_op, is_unique_refusal, merge, on, slate, slot, Conflict,
    SlateOp, Slot,
};
use worth_query_host::SnapshotRead;

#[test]
fn two_branches_completing_one_optional_key_merge_into_a_claimed_key() {
    let (_home, session) = slate();
    let row = insert(&session, slot(0, 1, "row", "first"));
    let feature = fork(&session);
    on(&session, feature, || {
        edit(
            &session,
            vec![SlateOp::SetSlotA {
                row,
                value: Some(1),
            }],
        )
        .unwrap();
    });
    edit(
        &session,
        vec![SlateOp::SetSlotB {
            row,
            value: Some(2),
        }],
    )
    .unwrap();
    let (conflicts, merged) = merge(&session, feature);
    assert_eq!(conflicts, []);
    merged.unwrap();
    let landed = session.pin().unwrap().view(row).unwrap();
    assert_eq!((landed.a, landed.b), (Some(1), Some(2)));
    let duplicate = || Slot {
        a: Some(1),
        b: Some(2),
        ..slot(2, 3, "twin", "second")
    };
    let refused = edit(&session, vec![insert_slot_op(duplicate())]).unwrap_err();
    assert!(is_unique_refusal(&refused), "{refused}");
    // Another key is free: only the merged key is claimed.
    edit(
        &session,
        vec![insert_slot_op(Slot {
            b: Some(3),
            ..duplicate()
        })],
    )
    .unwrap();
}

#[test]
fn a_merge_completing_a_key_another_row_holds_is_refused() {
    let (_home, session) = slate();
    let (first, second) = (
        insert(&session, slot(0, 1, "first", "a")),
        insert(&session, slot(0, 1, "second", "b")),
    );
    let feature = fork(&session);
    on(&session, feature, || {
        edit(
            &session,
            vec![
                SlateOp::SetSlotA {
                    row: first,
                    value: Some(1),
                },
                SlateOp::SetSlotA {
                    row: second,
                    value: Some(1),
                },
                SlateOp::SetSlotB {
                    row: second,
                    value: Some(2),
                },
            ],
        )
        .unwrap();
    });
    // Each branch alone keeps every key unique: `first` is only complete
    // once the merge joins the target's part with the source's.
    edit(
        &session,
        vec![SlateOp::SetSlotB {
            row: first,
            value: Some(2),
        }],
    )
    .unwrap();
    let (conflicts, merged) = merge(&session, feature);
    assert!(
        matches!(conflicts.as_slice(), [Conflict::Policy { .. }]),
        "{conflicts:?}"
    );
    assert!(merged.is_err());
    let kept = session.pin().unwrap();
    assert_eq!(kept.view(first).unwrap().a, None);
    assert_eq!(kept.view(second).unwrap().b, None);
}

#[test]
fn two_rows_exchanging_their_keys_in_one_commit_land() {
    let (_home, session) = slate();
    let keyed = |a, b, title| Slot {
        a: Some(a),
        b: Some(b),
        ..slot(0, 1, title, "keyed")
    };
    let first = insert(&session, keyed(1, 2, "first"));
    let second = insert(&session, keyed(3, 4, "second"));
    edit(
        &session,
        vec![
            SlateOp::SetSlotA {
                row: first,
                value: Some(3),
            },
            SlateOp::SetSlotB {
                row: first,
                value: Some(4),
            },
            SlateOp::SetSlotA {
                row: second,
                value: Some(1),
            },
            SlateOp::SetSlotB {
                row: second,
                value: Some(2),
            },
        ],
    )
    .unwrap();
    let pinned = session.pin().unwrap();
    let key = |row: worth_query_decl::EntityRef<Slot>| {
        let row = pinned.view(row).unwrap();
        (row.a, row.b)
    };
    assert_eq!(
        (key(first), key(second)),
        ((Some(3), Some(4)), (Some(1), Some(2)))
    );
    let refused = edit(&session, vec![insert_slot_op(keyed(1, 2, "third"))]).unwrap_err();
    assert!(is_unique_refusal(&refused), "{refused}");
}
