//! A boundary settles only the names of writers that are not held. A row
//! that departed a writer's output keeps its name, unclaimed, while a writer
//! of its pool may still run, so a writer may split it or lay it again. Its
//! name retires only once no writer of the pool may run, and the names
//! settled before then have woken whoever reads them.
use super::*;
use worth_query_host::SnapshotRead;

#[test]
fn a_held_raise_splits_a_peg_its_removed_neighbour_left_before_the_layout_boundary() {
    let rig = Rig::new(&["", "s:1=s1"], &["p:3=p0", ""], &[]);
    let p = rig.name_of(rig.peg("p"));
    // Member 1's layout settles its stud names while its raise is held, a
    // stage later. Member 0's peg has departed by then; the raise splits it.
    rig.edit(&[
        (0, Edit::Delete),
        (1, Edit::Plan("s:2=s1")),
        (1, Edit::Pegs("x:1<p#1 y:2<p#2")),
    ])
    .unwrap();
    let mut both = vec![rig.peg("x").id(), rig.peg("y").id()];
    both.sort();
    assert_eq!(rig.descendants(p), both);
}

#[test]
fn a_mark_splits_the_tag_its_stud_left_when_the_layout_rekeys_the_stud() {
    let rig = Rig::new(&["s:1=s0"], &[""], &[("s", "g:1=g0")]);
    let g = rig.name_of(rig.tag("g"));
    // The layout's stud names settle while the new stud's mark, unranked,
    // is held; the old stud's tag has departed by then.
    rig.shared.mark(&[("t", "h:1<g#1 k:2<g#2")]);
    rig.edit(&[(0, Edit::Plan("t:1=s0"))]).unwrap();
    let mut both = vec![rig.tag("h").id(), rig.tag("k").id()];
    both.sort();
    assert_eq!(rig.descendants(g), both);
}

#[test]
fn a_departed_tag_whose_mark_never_runs_again_retires_once_the_commit_settles() {
    let marks = [("s", "g:1=g0"), ("u", "v:1=v0")];
    let rig = Rig::new(&["s:1=s0 u:1=u0"], &[""], &marks);
    let (g, v) = (rig.name_of(rig.tag("g")), rig.name_of(rig.tag("v")));
    // Stud `s` leaves with no successor, so its mark never runs again,
    // while the other stud's mark is held behind the layout's boundary.
    rig.edit(&[(0, Edit::Plan("u:2=u0"))]).unwrap();
    assert!(matches!(
        rig.resolve(g, NameSelection::Exact),
        ResolvedName::Retired { .. }
    ));
    let tag = rig.tag("v");
    assert_eq!(
        rig.resolve(v, NameSelection::Exact),
        ResolvedName::Exact(tag.id())
    );
    let pin = rig.s.pin().unwrap();
    assert_eq!(pin.query(Tags).unwrap().rows().len(), 1);
    assert_eq!(pin.row(tag).unwrap().length, 1);
}

#[test]
fn a_raise_woken_at_the_layout_boundary_splits_a_peg_a_later_member_left() {
    // Member 2 leaves while member 1's layout retires the stud name and lays
    // a stud whose mark the layout's names hold. That boundary settles the
    // retirement, which wakes member 1's raise; the later member's departed
    // peg waits behind the boundary for that raise to split it.
    split_on_retirement("s:1! t:1=t0");
}

#[test]
fn a_raise_woken_by_the_last_names_settled_splits_a_peg_a_later_member_left() {
    // No stage boundary forms: member 1's layout only retires the stud name,
    // which settles once nothing else runs and wakes member 1's raise. The
    // departed peg still waits for that raise to split it.
    split_on_retirement("s:1!");
}

fn split_on_retirement(plan: &str) {
    let rig = Rig::new(&["", "s:1=s1", ""], &["", "", "p:3=p0"], &[]);
    let p = rig.name_of(rig.peg("p"));
    *rig.shared.watch.lock().unwrap() = Watch {
        raise: Some(Watched::Stud(rig.name_of(rig.stud("s")))),
        relay: Some("x:1<p#1 y:2<p#2"),
        ..Watch::default()
    };
    // Member 1's raise runs once to read the stud name it watches.
    rig.edit(&[(1, Edit::Bias(1))]).unwrap();
    rig.shared.seen.lock().unwrap().clear();
    rig.edit(&[(2, Edit::Delete), (1, Edit::Plan(plan))])
        .unwrap();
    let seen = rig.shared.seen.lock().unwrap().clone();
    assert_eq!(seen.last(), Some(&("raise", 1, Some(true))));
    let mut both = vec![rig.peg("x").id(), rig.peg("y").id()];
    both.sort();
    assert_eq!(rig.descendants(p), both);
}

#[test]
fn a_raise_that_drops_its_peg_lays_the_same_row_again_after_its_stage_boundary() {
    let rig = Rig::new(&["", "", ""], &["n:3=n0", "q:3=q0", ""], &[]);
    let (n, q) = (rig.peg("n"), rig.peg("q"));
    *rig.shared.watch.lock().unwrap() = Watch {
        raise: Some(Watched::Peg(rig.name_of(n))),
        relay: Some("q:3=q0"),
        ..Watch::default()
    };
    rig.shared.seen.lock().unwrap().clear();
    // Member 1's raise drops its peg in the wave where member 0's raise
    // retires the peg name it watches. Member 2's raise still runs at that
    // stage's boundary, so the row stays unclaimed, and the retirement
    // wakes member 1's raise to lay its peg again: the same row returns.
    rig.edit(&[
        (0, Edit::Pegs("n:3!")),
        (1, Edit::Pegs("")),
        (2, Edit::Bias(1)),
    ])
    .unwrap();
    let seen = rig.shared.seen.lock().unwrap().clone();
    let raised: Vec<_> = (seen.iter())
        .filter(|s| (s.0, s.1) == ("raise", 1))
        .collect();
    assert_eq!(
        raised,
        [&("raise", 1, Some(false)), &("raise", 1, Some(true))]
    );
    assert_eq!(rig.peg("q"), q);
    assert_eq!(
        rig.resolve(rig.name_of(q), NameSelection::Exact),
        ResolvedName::Exact(q.id())
    );
}
