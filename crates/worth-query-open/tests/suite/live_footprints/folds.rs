//! A live page folding a field its query does not select reads the field
//! for the fold alone: its rows are the ones a fresh query reads, without
//! the field, and an edit to it moves the fold and never a row.

use worth_query_host::{Frame, Pace, RowDelta, SnapshotRead};

use super::{insert, set, world, Account, Labels, World};

#[test]
fn a_fold_over_an_unselected_field_never_shows_it_on_the_rows() {
    let World { editor, viewer, .. } = world();
    let first = insert(&editor, "first", 1);
    insert(&editor, "second", 2);
    let mut live = viewer
        .live(Labels, Pace::immediate())
        .unwrap()
        .with_fold(Account::RANK);
    let Frame::Reset(page) = live.poll().unwrap() else {
        panic!("the first poll resets")
    };
    let fresh = viewer.pin().unwrap().query(Labels).unwrap();
    let shown = |rows: &[worth_query_host::DisclosedEntity<Account>]| {
        (rows.iter())
            .map(|row| {
                let label = row.field(Account::LABEL).cloned();
                (row.entity(), label, row.field(Account::RANK).cloned())
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(page.rows()), shown(fresh.rows()), "the fresh page");
    assert!(
        (page.rows().iter()).all(|row| row.field(Account::RANK).is_none()),
        "the folded rank is not shown"
    );
    assert_eq!(live.folded().map(|fold| fold.sum), Some(3));
    set(&editor, first, Account::RANK, 10);
    let Frame::Delta(deltas) = live.poll().unwrap() else {
        panic!("the fold moved")
    };
    assert_eq!(live.folded().map(|fold| fold.sum), Some(12));
    assert!(
        !(deltas.iter()).any(|delta| matches!(delta, RowDelta::Update { .. })),
        "no row carries the rank: {deltas:?}"
    );
}
