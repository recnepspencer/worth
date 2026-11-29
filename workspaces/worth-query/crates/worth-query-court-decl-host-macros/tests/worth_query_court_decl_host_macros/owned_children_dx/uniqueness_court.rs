//! A key is unique under its owner, and only there.
use worth_foundational::facade::AspectValue;
use worth_query_host::facade::primary_graph::WorthQueryOwnedRelationRefusal as Refusal;
use worth_query_host::facade::{
    WorthQueryRefusalCategory as Category, WorthQueryUserFacingRefusal,
};

use super::program::RunDenial;
use super::schema::Verb;
use super::Desk;

fn assert_collision(denial: RunDenial, key: &str) {
    let refusal = denial.owned_relation();
    assert!(
        matches!(
            &refusal,
            Some(Refusal::OwnedKeyCollision { key: AspectValue::String(held), .. }) if held.canonical_text() == key
        ),
        "{refusal:?} {denial:?}"
    );
    assert_eq!(denial.refusal_category(), Category::Conflict);
    assert!(denial.user_message().contains("already exists"));
}

#[test]
fn one_key_belongs_to_one_child_of_each_owner() {
    let desk = Desk::new();
    desk.add(1, &["p1", "p2"]).unwrap();
    desk.add(2, &["p1"]).unwrap();

    assert_collision(desk.add(1, &["p1"]).unwrap_err(), "p1");
    let rename = Verb::Rename {
        from: "p2".to_owned(),
        to: "p1".to_owned(),
    };
    assert_collision(desk.edit(1, rename).unwrap_err(), "p1");
    let reparent = Verb::Move {
        key: "p1".to_owned(),
        sketch: 2,
    };
    assert_collision(desk.edit(1, reparent).unwrap_err(), "p1");
    assert_collision(desk.add(1, &["p7", "p7"]).unwrap_err(), "p7");

    assert_eq!(desk.lists(1), ["p1", "p2"]);
    assert_eq!(desk.lists(2), ["p1"]);
}

#[test]
fn a_released_key_is_free_for_its_owner_and_a_moved_child_takes_its_key_along() {
    let desk = Desk::new();
    desk.add(1, &["p1", "p2"]).unwrap();
    let rename = |from: &str, to: &str| Verb::Rename {
        from: from.to_owned(),
        to: to.to_owned(),
    };
    desk.edit(1, rename("p1", "p3")).unwrap();
    desk.edit(1, rename("p2", "p1")).unwrap();
    assert_eq!(desk.lists(1), ["p1", "p3"]);

    let key = "p3".to_owned();
    desk.edit(1, Verb::Move { key, sketch: 2 }).unwrap();
    assert!(!desk.holds(1, "p3"));
    assert!(desk.holds(2, "p3"));
    desk.add(1, &["p3"]).unwrap();
    assert_eq!(desk.lists(1), ["p1", "p3"]);
}
