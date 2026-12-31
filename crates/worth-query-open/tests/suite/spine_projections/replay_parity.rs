//! Picking or reverting one commit's field edits keeps every projection of
//! the row equal to its fields: the unique claim, the interval and the
//! joined text follow the fields the replay leaves, together with edits
//! made since.

use super::{
    edit, fork, found, insert, insert_slot_op, is_unique_refusal, on, slate, slot, stabbed, text,
    SlateOp, Slot,
};
use worth_query_host::SnapshotRead;

#[test]
fn reverting_a_commit_restores_its_projections_beside_later_edits() {
    let (_home, session) = slate();
    let row = insert(&session, slot(10, 20, "alpha", "beta"));
    edit(
        &session,
        vec![SlateOp::SetSlotB {
            row,
            value: Some(2),
        }],
    )
    .unwrap();
    let (_, moved) = edit(
        &session,
        vec![
            SlateOp::SetSlotA {
                row,
                value: Some(1),
            },
            SlateOp::SetSlotStart { row, value: 0 },
            SlateOp::SetSlotTitle {
                row,
                value: text("gamma"),
            },
        ],
    )
    .unwrap();
    edit(
        &session,
        vec![
            SlateOp::SetSlotEnd { row, value: 30 },
            SlateOp::SetSlotBody {
                row,
                value: text("delta"),
            },
        ],
    )
    .unwrap();
    session.branches().revert_commit(moved).unwrap();
    let fields = session.pin().unwrap().view(row).unwrap();
    assert_eq!((fields.a, fields.start, fields.end), (None, 10, 30));
    assert_eq!(stabbed(&session, 5), []);
    assert_eq!(stabbed(&session, 25), [row.id()]);
    assert_eq!(found(&session, "alpha"), [row.id()]);
    assert_eq!(found(&session, "delta"), [row.id()]);
    assert_eq!(found(&session, "gamma"), []);
    // The reverted part released the key: another row may take it.
    edit(
        &session,
        vec![insert_slot_op(Slot {
            a: Some(1),
            b: Some(2),
            ..slot(0, 1, "other", "row")
        })],
    )
    .unwrap();
}

#[test]
fn picking_a_commit_claims_the_key_and_moves_the_interval_it_completes() {
    let (_home, session) = slate();
    let row = insert(&session, slot(10, 20, "alpha", "beta"));
    let feature = fork(&session);
    let picked = on(&session, feature, || {
        let (_, picked) = edit(
            &session,
            vec![
                SlateOp::SetSlotA {
                    row,
                    value: Some(1),
                },
                SlateOp::SetSlotStart { row, value: 0 },
                SlateOp::SetSlotTitle {
                    row,
                    value: text("gamma"),
                },
            ],
        )
        .unwrap();
        picked
    });
    edit(
        &session,
        vec![
            SlateOp::SetSlotB {
                row,
                value: Some(2),
            },
            SlateOp::SetSlotEnd { row, value: 30 },
            SlateOp::SetSlotBody {
                row,
                value: text("delta"),
            },
        ],
    )
    .unwrap();
    session.branches().cherry_pick(picked).unwrap();
    let fields = session.pin().unwrap().view(row).unwrap();
    assert_eq!((fields.a, fields.b), (Some(1), Some(2)));
    assert_eq!(stabbed(&session, 5), [row.id()]);
    assert_eq!(stabbed(&session, 25), [row.id()]);
    assert_eq!(found(&session, "gamma"), [row.id()]);
    assert_eq!(found(&session, "delta"), [row.id()]);
    let refused = edit(
        &session,
        vec![insert_slot_op(Slot {
            a: Some(1),
            b: Some(2),
            ..slot(0, 1, "twin", "row")
        })],
    )
    .unwrap_err();
    assert!(is_unique_refusal(&refused), "{refused}");
}
