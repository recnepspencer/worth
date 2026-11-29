//! A key is unique under its owner, and only there.
use std::sync::Arc;

use worth_foundational::facade::AspectValue;
use worth_query_host::facade::primary_graph::WorthQueryOwnedRelationRefusal as Refusal;
use worth_query_host::facade::{
    WorthQueryRefusalCategory as Category, WorthQueryUserFacingRefusal,
};

use super::handler::race_next_edit_on_this_thread;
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

/// Commits `competitor` on another thread after this thread's `edit` decided
/// and before it commits, and returns how the edit ended.
fn edit_racing(
    desk: &Arc<Desk>,
    edit: (u64, Verb),
    competitor: (u64, Verb),
) -> Result<(), RunDenial> {
    let racing = Arc::clone(desk);
    race_next_edit_on_this_thread(move || {
        std::thread::scope(|threads| {
            threads
                .spawn(|| racing.edit(competitor.0, competitor.1))
                .join()
                .expect("the competitor runs")
                .expect("the competitor commits");
        });
    });
    desk.edit(edit.0, edit.1)
}

#[test]
fn racing_inserts_of_one_key_under_one_owner_commit_exactly_one_child() {
    let desk = Arc::new(Desk::new());
    let add = |keys: &[&str]| Verb::Add {
        keys: keys.iter().map(|key| (*key).to_owned()).collect(),
        marked: false,
    };

    // Neither insert read the other's key, so only the key law can stop them.
    let loser = edit_racing(&desk, (1, add(&["p1", "p2"])), (1, add(&["p1"])));
    assert_collision(loser.unwrap_err(), "p1");
    assert_eq!(desk.lists(1), ["p1"]);

    // The same race over another key or under another owner commits both.
    edit_racing(&desk, (1, add(&["p3"])), (1, add(&["p4"]))).unwrap();
    edit_racing(&desk, (1, add(&["p5"])), (2, add(&["p5"]))).unwrap();
    assert_eq!(desk.lists(1), ["p1", "p3", "p4", "p5"]);
    assert_eq!(desk.lists(2), ["p5"]);
}
