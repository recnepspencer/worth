//! A reader awakened by names can still consume a departing row or
//! relinquish a borrowed slot, even when the graph had gone quiet.
use super::*;
use worth_query_host::{Resolutions, MAIN};

#[test]
fn a_drafted_stud_split_wakes_the_raise_that_splits_a_departing_peg() {
    let rig = Rig::new(&["", "", ""], &["", "", "p:3=p0"], &[]);
    let peg = rig.name_of(rig.peg("p"));
    let branches = rig.s.branches();
    let draft = branches.create("divide").unwrap();
    branches.switch(draft).unwrap();
    rig.edit(&[(1, Edit::Plan("s:3=s0"))]).unwrap();
    let stud = rig.name_of(rig.stud("s"));
    rig.edit(&[(1, Edit::Plan("a:1<s#1 b:2<s#2")), (2, Edit::Delete)])
        .unwrap();
    branches.switch(MAIN).unwrap();
    // Main never saw the original stud. Only the arrival of its lineage
    // can wake the reader registered here.
    watch_split(&rig, stud);
    branches
        .merge_branch(draft, &Resolutions::new(), None, None)
        .unwrap();
    check_splits(&rig, stud, peg);
}

#[test]
fn a_completed_stud_split_wakes_the_raise_that_splits_a_departing_peg() {
    let rig = Rig::new(&["", "s:3=s0", ""], &["", "", "p:3=p0"], &[]);
    let stud = rig.name_of(rig.stud("s"));
    let peg = rig.name_of(rig.peg("p"));
    let split = "a:1<s#1 b:2<s#2";
    // Learn the stable name of one side, then undo. Watching that side
    // avoids waking Raise on the removal of the original stud.
    rig.edit(&[(1, Edit::Plan(split))]).unwrap();
    let side = rig.name_of(rig.stud("a"));
    rig.s.history().undo().unwrap();
    watch_split(&rig, side);
    rig.edit(&[(1, Edit::Plan(split)), (2, Edit::Delete)])
        .unwrap();
    assert_eq!(rig.name_of(rig.stud("a")), side);
    check_splits(&rig, stud, peg);
}

fn watch_split(rig: &Rig, name: EntityName) {
    *rig.shared.watch.lock().unwrap() = Watch {
        split: Some(name),
        relay: Some("x:1<p#1 y:2<p#2"),
        ..Watch::default()
    };
    rig.edit(&[(1, Edit::Bias(1))]).unwrap();
}

fn check_splits(rig: &Rig, stud: EntityName, peg: EntityName) {
    let mut studs = [rig.stud("a").id(), rig.stud("b").id()];
    let mut pegs = [rig.peg("x").id(), rig.peg("y").id()];
    studs.sort();
    pegs.sort();
    assert_eq!(rig.descendants(stud), studs);
    assert_eq!(rig.descendants(peg), pegs);
}

#[test]
fn a_birth_in_a_drafted_pool_waits_for_the_departing_studs_name() {
    let rig = Rig::new(&["s:3=s0", "old:1=s1"], &["", ""], &[]);
    let stud = rig.name_of(rig.stud("s"));
    let old = rig.stud("old");
    let name = rig.name_of(old);
    let branches = rig.s.branches();
    let draft = branches.create("divide-and-rekey").unwrap();
    branches.switch(draft).unwrap();
    rig.edit(&[
        (0, Edit::Plan("a:1<s#1 b:2<s#2")),
        (1, Edit::Plan("new:1=s1")),
    ])
    .unwrap();
    branches.switch(MAIN).unwrap();
    rig.edit(&[(1, Edit::Bias(1))]).unwrap();
    branches
        .merge_branch(draft, &Resolutions::new(), None, None)
        .unwrap();
    assert_ne!(rig.stud("new"), old);
    assert_eq!(rig.name_of(rig.stud("new")), name);
    assert_eq!(rig.descendants(stud).len(), 2);
}

#[test]
fn a_lending_raise_woken_by_retirement_can_omit_the_borrowed_peg() {
    let rig = Rig::new(&["", ""], &["p:3=p0", "q:2=q0"], &[]);
    let q = rig.peg("q");
    let name = rig.name_of(q);
    *rig.shared.watch.lock().unwrap() = Watch {
        raise: Some(rig.name_of(rig.peg("p"))),
        relay: Some(""),
        ..Watch::default()
    };
    // Retire the name, leaving the row in member 1's slot. Member 0
    // revives it elsewhere and retires p, waking the lender to omit q.
    rig.edit(&[(1, Edit::Pegs("q:2!"))]).unwrap();
    assert_eq!(rig.peg("q"), q);
    assert_eq!(rig.s.pin().unwrap().name_of(q.id()).unwrap(), None);
    rig.edit(&[(0, Edit::Pegs("p:3! there:4=q0"))]).unwrap();
    assert_eq!(rig.peg("there"), q);
    assert_eq!(rig.name_of(q), name);
    assert_eq!(rig.s.pin().unwrap().query(Pegs).unwrap().rows().len(), 2);
}
