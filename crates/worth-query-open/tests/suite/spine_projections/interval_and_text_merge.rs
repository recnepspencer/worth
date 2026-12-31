//! A composite index follows the fields a merge lands: one branch moving an
//! interval's start and another its end, or one editing a title and another
//! a body, merge without conflict, and the interval and the joined text
//! answer for the merged fields at once.

use super::{edit, fork, found, insert, merge, on, slate, slot, stabbed, text, SlateOp};
use worth_query_host::SnapshotRead;

#[test]
fn bounds_moved_apart_on_two_branches_merge_into_the_merged_interval() {
    let (_home, session) = slate();
    let row = insert(&session, slot(10, 20, "span", "text"));
    let feature = fork(&session);
    on(&session, feature, || {
        edit(&session, vec![SlateOp::SetSlotStart { row, value: 0 }]).unwrap();
    });
    edit(&session, vec![SlateOp::SetSlotEnd { row, value: 30 }]).unwrap();
    let (conflicts, merged) = merge(&session, feature);
    assert_eq!(conflicts, []);
    merged.unwrap();
    let landed = session.pin().unwrap().view(row).unwrap();
    assert_eq!((landed.start, landed.end), (0, 30));
    for point in [0, 5, 15, 25, 30] {
        assert_eq!(stabbed(&session, point), [row.id()], "point {point}");
    }
    assert_eq!(stabbed(&session, 31), []);
}

#[test]
fn a_title_and_a_body_edited_on_two_branches_merge_into_the_joined_text() {
    let (_home, session) = slate();
    let row = insert(&session, slot(0, 1, "alpha", "beta"));
    let feature = fork(&session);
    on(&session, feature, || {
        edit(
            &session,
            vec![SlateOp::SetSlotTitle {
                row,
                value: text("gamma"),
            }],
        )
        .unwrap();
    });
    edit(
        &session,
        vec![SlateOp::SetSlotBody {
            row,
            value: text("delta"),
        }],
    )
    .unwrap();
    let (conflicts, merged) = merge(&session, feature);
    assert_eq!(conflicts, []);
    merged.unwrap();
    assert_eq!(found(&session, "gamma"), [row.id()]);
    assert_eq!(found(&session, "delta"), [row.id()]);
    assert_eq!(found(&session, "alpha"), []);
    assert_eq!(found(&session, "beta"), []);
}
