//! `cascade_delete = false`: an owner keeps its children, and neither its own
//! deletion nor a cascade that reaches it may strand them.
use worth_query_host::facade::primary_graph::{
    InvariantViolationFields as Fields, WorthQueryOwnedRelationRefusal as Refusal,
};

use super::handler::observed;
use super::program::RunDenial;
use super::schema::Verb;
use super::Desk;

fn label(desk: &Desk, key: &str, label: &str) -> Result<(), RunDenial> {
    desk.edit(
        1,
        Verb::Label {
            key: key.to_owned(),
            label: label.to_owned(),
        },
    )
}

fn unlabel(desk: &Desk, key: &str, label: &str) {
    desk.edit(
        1,
        Verb::Unlabel {
            key: key.to_owned(),
            label: label.to_owned(),
        },
    )
    .unwrap();
}

fn delete_element(desk: &Desk, key: &str) -> Result<(), RunDenial> {
    let key = key.to_owned();
    desk.edit(1, Verb::DeleteElement { key })
}

/// Two elements, each owning one pinned mark, the second keeping one label.
fn labelled_sketch() -> Desk {
    let desk = Desk::new();
    let add = Verb::Add {
        keys: vec!["p1".to_owned(), "p2".to_owned()],
        marked: true,
    };
    desk.edit(1, add).unwrap();
    label(&desk, "p2", "l1").unwrap();
    desk
}

/// Live elements, marks and labels, owned or orphaned, seen from the other sketch.
fn census(desk: &Desk) -> (usize, usize, usize) {
    let keys = ["p1", "p2", "l1"].map(str::to_owned).to_vec();
    desk.edit(2, Verb::Census { keys }).unwrap();
    let seen = observed();
    (seen.elements, seen.marks, seen.labels)
}

fn assert_intact(desk: &Desk) {
    assert_eq!(census(desk), (2, 2, 1));
    assert_eq!(desk.lists(1), ["p1", "p2"]);
}

#[test]
fn a_cascade_that_reaches_a_keeping_owner_refuses_with_no_partial_delete() {
    let desk = labelled_sketch();

    let denial = desk.edit(1, Verb::DeleteSketch).unwrap_err();
    assert!(
        matches!(
            denial.owned_relation(),
            Some(Refusal::DeletionRestricted { .. })
        ),
        "{denial:?}"
    );
    assert_intact(&desk);

    unlabel(&desk, "p2", "l1");
    desk.edit(1, Verb::DeleteSketch).unwrap();
    assert_eq!(census(&desk), (0, 0, 0));
}

#[test]
fn deleting_a_keeping_owner_itself_refuses_until_its_children_are_gone() {
    let desk = labelled_sketch();

    let denial = delete_element(&desk, "p2").unwrap_err();
    assert!(
        matches!(
            denial.relation_law(),
            Some(Fields::RelationEndpointDeletionIntegrity { .. })
        ),
        "{denial:?}"
    );
    assert_intact(&desk);

    unlabel(&desk, "p2", "l1");
    delete_element(&desk, "p2").unwrap();
    assert_eq!(census(&desk), (1, 1, 0));
    assert_eq!(desk.lists(1), ["p1"]);
}

#[test]
fn a_keeping_owners_child_keys_are_unique_under_it() {
    let desk = labelled_sketch();
    label(&desk, "p1", "l1").unwrap();

    let denial = label(&desk, "p2", "l1").unwrap_err();
    assert!(
        matches!(
            denial.owned_relation(),
            Some(Refusal::OwnedKeyCollision { .. })
        ),
        "{denial:?}"
    );
    unlabel(&desk, "p2", "l1");
    label(&desk, "p2", "l1").unwrap();
}
