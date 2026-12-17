//! A boundary settles a pool's names only as far as their lineage has
//! come. A split with one side so far, or a split of a row yet to depart,
//! waits while a writer of the pool may still run, for that writer may lay
//! the other side or free the row. Only the settlement's end refuses a
//! lineage still incomplete.
use super::*;

#[test]
fn a_split_waits_for_its_other_side_from_a_later_members_layout() {
    let rig = Rig::new(&["s:3=s0", ""], &["", ""], &[]);
    let s = rig.name_of(rig.stud("s"));
    // Member 0's layout lays one side of its stud, and its raise's peg holds
    // member 1's layout behind a boundary; member 1's layout lays the other.
    rig.edit(&[
        (0, Edit::Plan("x:1<s#1")),
        (0, Edit::Pegs("p:3=p0")),
        (1, Edit::Plan("y:2<s#2")),
    ])
    .unwrap();
    let mut both = vec![rig.stud("x").id(), rig.stud("y").id()];
    both.sort();
    assert_eq!(rig.descendants(s), both);
}

#[test]
fn a_split_waits_for_a_side_a_layout_held_behind_a_raise_lays() {
    let rig = Rig::new(&["s:3=s0", "", ""], &["", "", ""], &[]);
    let s = rig.name_of(rig.stud("s"));
    // Members 0 and 1 lay two sides of the stud, and member 1's raise holds
    // member 2's layout, which lays the third, behind a boundary.
    rig.edit(&[
        (0, Edit::Plan("x:1<s#1")),
        (1, Edit::Plan("y:1<s#2")),
        (1, Edit::Pegs("p:2=p0")),
        (2, Edit::Plan("z:1<s#3")),
    ])
    .unwrap();
    let mut all = vec![rig.stud("x").id(), rig.stud("y").id(), rig.stud("z").id()];
    all.sort();
    assert_eq!(rig.descendants(s), all);
}

#[test]
fn a_split_waits_for_a_removed_later_member_to_free_the_peg_it_splits() {
    let rig = Rig::new(&["", "s:1=s1", ""], &["", "", "p:3=p0"], &[]);
    let p = rig.name_of(rig.peg("p"));
    // Member 0's raise splits the peg member 2 raised, at a boundary that
    // holds member 1's layout behind it; member 2 leaves in the same commit.
    rig.edit(&[
        (0, Edit::Pegs("x:1<p#1 y:2<p#2")),
        (1, Edit::Plan("s:2=s1")),
        (2, Edit::Delete),
    ])
    .unwrap();
    let mut both = vec![rig.peg("x").id(), rig.peg("y").id()];
    both.sort();
    assert_eq!(rig.descendants(p), both);
}

#[test]
fn a_split_left_with_one_side_is_refused_once_the_commit_settles() {
    let rig = Rig::new(&["s:3=s0", ""], &["", ""], &[]);
    let (s, name) = (rig.stud("s"), rig.name_of(rig.stud("s")));
    let refused = rig
        .edit(&[(0, Edit::Plan("x:1<s#1")), (0, Edit::Pegs("p:3=p0"))])
        .unwrap_err();
    assert!(
        format!("{refused:?}").contains("distinct sides"),
        "{refused:?}"
    );
    assert_eq!(rig.stud("s"), s);
    assert_eq!(
        rig.resolve(name, NameSelection::Exact),
        ResolvedName::Exact(s.id())
    );
}

#[test]
fn a_merge_waits_for_a_later_layout_to_release_its_other_input() {
    let rig = Rig::new(&["a:1=a0", "b:2=b0"], &["", ""], &[]);
    let parents = ["a", "b"].map(|key| rig.name_of(rig.stud(key)));
    rig.edit(&[
        (0, Edit::Plan("both:3<a+b")),
        (0, Edit::Pegs("p:3=p0")),
        (1, Edit::Plan("")),
    ])
    .unwrap();
    for name in parents {
        assert_eq!(
            rig.resolve(name, NameSelection::AllDescendants),
            ResolvedName::Exact(rig.stud("both").id())
        );
    }
}

#[test]
fn an_incomplete_merge_is_refused_after_the_last_writer_runs() {
    let rig = Rig::new(&["a:1=a0", "b:2=b0"], &["", ""], &[]);
    let before = rig.s.pin().unwrap().commit();
    let refused = rig
        .edit(&[
            (0, Edit::Plan("both:3<a+b")),
            (0, Edit::Pegs("p:3=p0")),
            (1, Edit::Plan("b:4=b0")),
        ])
        .unwrap_err();
    assert!(
        format!("{refused:?}").contains("missing prior key"),
        "{refused:?}"
    );
    assert_eq!(rig.s.pin().unwrap().commit(), before);
}

#[test]
fn a_drafted_split_lands_after_both_siblings_exist_even_if_their_plans_are_silent() {
    use worth_query_host::{Resolutions, MAIN};

    let rig = Rig::new(&["s:3=s0", ""], &["", ""], &[]);
    let parent = rig.name_of(rig.stud("s"));
    let branches = rig.s.branches();
    let draft = branches.create("split").unwrap();
    branches.switch(draft).unwrap();
    rig.edit(&[(0, Edit::Plan("x:1<s#1")), (1, Edit::Plan("y:2<s#2"))])
        .unwrap();
    // Only the draft now records the split. The peg separates the layouts
    // when both commits land as one, so y is absent at the first boundary.
    rig.edit(&[
        (0, Edit::Plan("x:1")),
        (0, Edit::Pegs("p:3=p0")),
        (1, Edit::Plan("y:2")),
    ])
    .unwrap();
    let names = ["x", "y"].map(|key| rig.name_of(rig.stud(key)));
    branches.switch(MAIN).unwrap();
    rig.edit(&[(1, Edit::Bias(1))]).unwrap();
    branches
        .merge_branch(draft, &Resolutions::new(), None, None)
        .unwrap();
    assert_eq!(["x", "y"].map(|key| rig.name_of(rig.stud(key))), names);
    let mut both = vec![rig.stud("x").id(), rig.stud("y").id()];
    both.sort();
    assert_eq!(rig.descendants(parent), both);
}
