//! Readmit a source-owned schema image through a real Directory Home.
use super::*;

fn revision(sketches: &Sketches) -> u64 {
    sketches
        .session()
        .snapshot(|basis| basis.selected_commit().ordinal())
        .unwrap()
}

#[test]
fn directory_home_reopens_with_source_ownership_before_the_first_edit() {
    let sketches = Sketches::open(Store::Directory, "reopen-before-edit");
    assert_eq!(revision(&sketches), 0);
    assert!(sketches.outline().is_none());

    let reopened = sketches.reopen();
    assert_eq!(revision(&reopened), 0);
    assert!(reopened.outline().is_none());
    reopened.draw(&["edge"]);
    assert!(revision(&reopened) > 0);
    assert_eq!(reopened.outline().unwrap().captured, "1/edge#1=unsolved");
}

#[test]
fn directory_home_reopens_with_a_committed_source_owned_publication() {
    let sketches = Sketches::open(Store::Directory, "reopen-after-publication");
    sketches.draw(&["edge"]);
    let committed = revision(&sketches);
    assert!(committed > 0);
    assert_eq!(sketches.outline().unwrap().captured, "1/edge#1=unsolved");

    let reopened = sketches.reopen();
    assert_eq!(revision(&reopened), committed);
    assert_eq!(reopened.outline().unwrap().captured, "1/edge#1=unsolved");
    reopened.solve("edge", Solved::Approximate(7));
    assert_eq!(
        reopened.outline().unwrap().captured,
        "1/edge#1=approximate 7"
    );
}
