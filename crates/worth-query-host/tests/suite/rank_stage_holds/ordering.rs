//! An earlier member's raise is never held behind a later member's layout,
//! though that layout sits a stage before it: dispatch reaches the raise
//! first, and the layout reads what the raise publishes once its names have
//! settled. A member's own raise is still held behind its own layout, even
//! when what its layout emits wakes it in the middle of a wave.
use super::*;

#[test]
fn an_earlier_members_raise_settles_before_a_later_members_layout_reads_its_pegs() {
    let rig = Rig::new(&["a:1=a0", "s:1=s1"], &["p:3=p0 q:7=q0", ""], &[]);
    let (p, q) = (rig.peg("p"), rig.peg("q"));
    rig.edit(&[(1, Edit::Host(Some(q))), (1, Edit::After(0))])
        .unwrap();
    assert_eq!(rig.output(1), 7);
    let (peg, stud) = (rig.name_of(p), rig.name_of(rig.stud("s")));
    *rig.shared.watch.lock().unwrap() = Watch {
        layout: Some(peg),
        raise: Some(Watched::Stud(stud)),
        ..Watch::default()
    };
    rig.shared.seen.lock().unwrap().clear();

    // Member 0's raise, a stage after member 1's layout but a rank before
    // it, publishes the peg member 1 hosts on and the output member 1 reads
    // directly, and retires the peg name member 1's layout resolves. Member
    // 1's own raise reads the stud name its layout retires.
    rig.edit(&[
        (0, Edit::Pegs("p:3! q:8=q0")),
        (0, Edit::Bias(5)),
        (1, Edit::Bias(1)),
        (1, Edit::Plan("s:1!")),
    ])
    .unwrap();
    assert_eq!(rig.output(1), 1 + 8 + 5);
    let seen = rig.shared.seen.lock().unwrap().clone();
    let seen: Vec<_> = (seen.into_iter())
        .filter(|&(producer, at, _)| (producer, at) != ("layout", 0))
        .collect();
    assert_eq!(
        seen,
        [
            ("raise", 0, None),
            ("layout", 1, Some(true)),
            ("raise", 1, Some(true)),
        ],
    );
    assert!(matches!(
        rig.resolve(peg, NameSelection::Exact),
        ResolvedName::Retired { .. }
    ));
    let q = rig.peg("q");
    assert_eq!(
        rig.resolve(rig.name_of(q), NameSelection::Exact),
        ResolvedName::Exact(q.id())
    );
}

#[test]
fn a_held_raise_woken_inside_a_wave_still_publishes_before_a_later_layout_reads_it() {
    let rig = Rig::new(&["s:1=s0", ""], &["q:3=q0", ""], &[]);
    let q = rig.peg("q");
    rig.shared.watch.lock().unwrap().stud = Some(rig.stud("s"));
    rig.edit(&[
        (0, Edit::Bias(2)),
        (1, Edit::Host(Some(q))),
        (1, Edit::After(0)),
    ])
    .unwrap();
    assert_eq!(rig.output(1), 2 + 3);
    // Member 0's raise reads its own layout's stud, so the layout's new
    // length wakes the raise while it is held behind that layout's names.
    // Member 1's layout reads what the raise publishes.
    rig.edit(&[(0, Edit::Plan("s:2=s0")), (1, Edit::Bias(1))])
        .unwrap();
    assert_eq!(rig.output(1), 1 + 2 + 3);
}
