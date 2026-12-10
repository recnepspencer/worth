//! A fields aspect both sides changed merges field by field against the
//! base: edits of different fields both land, equal edits agree, and only
//! a field both sides changed differently conflicts — in a branch merge
//! and in a gesture adoption alike.

use worth_id::{BranchId, EntityId};
use worth_relational::{
    no_note, ConflictKind, DurabilityPolicy, Home, MergeOptions, Resolutions, MAIN,
};
use worth_value::Value;

use super::fixture::{home, labelled, text, LABEL};

fn put(home: &Home, branch: BranchId, node: EntityId, name: &str, rank: i64) {
    home.act(branch, |tx| {
        tx.put(node, LABEL, vec![text(name), Value::Int(rank)])
    })
    .unwrap();
}

fn label_on(home: &Home, node: EntityId) -> Option<Vec<Value>> {
    home.begin(MAIN, None).unwrap().get(node, LABEL).unwrap()
}

#[test]
fn edits_of_different_fields_of_one_aspect_both_land() {
    let home = home();
    let node = labelled(&home, "alpha", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    put(&home, MAIN, node, "alpha", 2);
    put(&home, fork, node, "beta", 1);
    let preview = home.preview_merge(MAIN, fork, &Resolutions::new()).unwrap();
    assert!(preview.conflicts.is_empty());
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    assert_eq!(
        label_on(&home, node),
        Some(vec![text("beta"), Value::Int(2)])
    );
}

#[test]
fn one_field_both_sides_changed_differently_conflicts() {
    let home = home();
    let node = labelled(&home, "alpha", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    put(&home, MAIN, node, "gamma", 2);
    put(&home, fork, node, "beta", 2);
    let preview = home.preview_merge(MAIN, fork, &Resolutions::new()).unwrap();
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(preview.conflicts[0].kind(), ConflictKind::BothModified);
}

#[test]
fn a_gesture_adoption_merges_field_by_field_with_its_moved_parent() {
    let home = home();
    let node = labelled(&home, "alpha", 1);
    let gesture = home.begin_gesture(MAIN).unwrap();
    put(&home, gesture, node, "dragged", 1);
    put(&home, MAIN, node, "alpha", 7);
    home.adopt_gesture(gesture, None, None).unwrap();
    assert_eq!(
        label_on(&home, node),
        Some(vec![text("dragged"), Value::Int(7)])
    );
}
