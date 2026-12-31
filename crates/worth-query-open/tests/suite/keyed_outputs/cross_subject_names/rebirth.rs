use super::landings::{beside, landings};
use super::*;
use std::collections::BTreeMap;
use worth_query_host::CommitId;
use worth_query_host::SnapshotRead;

#[test]
fn adopting_a_reborn_slot_keeps_its_new_name() {
    let w = setup(&RamDisk::new(), &["p=first"]);
    let first = w.name(0, "p");
    let gesture = w.s.begin_gesture().unwrap();
    w.redraft(&gesture, &[], &[(0, "")]).unwrap();
    w.redraft(&gesture, &[], &[(0, "p=second")]).unwrap();
    let second = named(&gesture.pin().unwrap())["0/p"];
    assert_ne!(first, second);
    gesture.adopt(None).unwrap();
    assert_eq!(w.name(0, "p"), second);
    assert!(w.now(first).is_empty());
}

#[test]
fn a_reborn_slot_lands_across_unrelated_edits_on_both_sides() {
    beside(
        &["p=first", "", ""],
        &[&[(0, "")], &[(1, "q=middle")], &[(0, "p=second")]],
        &[&[(2, "r=target")]],
        |w, names, result| {
            result.unwrap();
            assert_eq!(w.name(0, "p"), names[3]["0/p"]);
            assert_eq!(w.name(1, "q"), names[2]["1/q"]);
            assert_eq!(w.now(w.name(2, "r")), ["2/r"]);
            assert!(w.now(names[0]["0/p"]).is_empty());
        },
    );
}

#[test]
fn independently_reborn_slots_refuse_without_changing_the_target() {
    beside(
        &["p=first"],
        &[&[(0, "")], &[(0, "p=incoming")]],
        &[&[(0, "")], &[(0, "p=local")]],
        |w, names, result| {
            assert_eq!(result, Err("divergent emitted names"));
            let incoming = names[2]["0/p"];
            let local = w.name(0, "p");
            assert_ne!(local, incoming);
            assert_eq!(w.now(local), ["0/p"]);
            assert!(w.now(names[0]["0/p"]).is_empty());
            assert!(resolved(&w.s, incoming).is_err());
        },
    );
}

#[test]
fn each_intermediate_birth_stays_retired() {
    landings(
        &["p=first"],
        &[
            (&[], &[(0, "")]),
            (&[], &[(0, "p=second")]),
            (&[], &[(0, "")]),
            (&[], &[(0, "p=third")]),
        ],
        |w, names| {
            for step in [0, 2] {
                assert!(w.now(names[step]["0/p"]).is_empty());
            }
            assert_eq!(w.now(names[4]["0/p"]), ["0/p"]);
        },
    );
}

#[test]
fn reunion_and_resplit_keep_the_new_descendants_even_with_the_same_final_plan() {
    let split = "p<w#1 q<w#2";
    let disk = RamDisk::new();
    let w = setup(&disk, &["w=root"]);
    let root = w.name(0, "w");
    w.plan(&[(0, split)]).unwrap();
    let old = w.names();
    let gesture = w.s.begin_gesture().unwrap();
    w.redraft(&gesture, &[], &[(0, "w<p+q")]).unwrap();
    let joined = named(&gesture.pin().unwrap())["0/w"];
    w.redraft(&gesture, &[], &[(0, split)]).unwrap();
    let new = named(&gesture.pin().unwrap());
    assert_ne!(old["0/p"], new["0/p"]);
    gesture.adopt(None).unwrap();
    let direct = setup(&RamDisk::new(), &["w=root"]);
    for plan in [split, "w<p+q", split] {
        direct.plan(&[(0, plan)]).unwrap();
    }
    assert_eq!(direct.names(), new);
    let check = |s: &Session<Storage>| {
        assert_eq!(named(&s.pin().unwrap()), new);
        for name in [root, joined, old["0/p"], old["0/q"], new["0/p"], new["0/q"]] {
            assert_eq!(resolved(s, name).unwrap(), direct.now(name));
        }
    };
    check(&w.s);
    let who = w.s.principal();
    worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
    drop(w);
    disk.crash();
    let (home, _) = open_storage(&disk);
    check(&home.session(who).unwrap());
}

#[test]
fn restoring_the_base_name_on_target_is_still_an_independent_change() {
    let w = setup(&RamDisk::new(), &["p=first"]);
    let first = w.name(0, "p");
    let holder = w.parcel(0, "p");
    let gesture = w.s.begin_gesture().unwrap();
    w.redraft(&gesture, &[], &[(0, "")]).unwrap();
    w.redraft(&gesture, &[], &[(0, "p=second")]).unwrap();
    w.plan(&[(0, "")]).unwrap();
    w.plan(&[(0, "p=first")]).unwrap();
    assert_eq!(w.parcel(0, "p"), holder);
    let before = w.s.pin().unwrap().commit();
    assert_eq!(refusal(gesture.adopt(None)), "divergent emitted names");
    assert_eq!(w.s.pin().unwrap().commit(), before);
    assert_eq!(w.name(0, "p"), first);
}

/// Adopts one gesture that makes each of `plans` the shelf's plan in turn.
fn adopted(w: &World, plans: &[&str]) -> CommitId {
    let gesture = w.s.begin_gesture().unwrap();
    for plan in plans {
        w.redraft(&gesture, &[], &[(0, plan)]).unwrap();
    }
    gesture.adopt(None).unwrap().commit().unwrap()
}

/// Reverting the adoption hands the slot back to the occurrence it replaced,
/// and reverting that hands it over again.
#[test]
fn reverting_an_adopted_rebirth_returns_the_slot_to_its_first_name() {
    let disk = RamDisk::new();
    let w = setup(&disk, &["p=first"]);
    let (first, holder) = (w.name(0, "p"), w.parcel(0, "p"));
    let adoption = adopted(&w, &["", "p=second"]);
    let (second, replacement) = (w.name(0, "p"), w.parcel(0, "p"));
    assert_ne!(first, second);
    assert_ne!(holder, replacement);

    let owns = |s: &Session<Storage>, (name, id): (EntityName, EntityRef<Parcel>), gone| {
        assert_eq!(parcels(s), BTreeMap::from([(id.id(), "0/p".into())]));
        assert_eq!(s.pin().unwrap().name_of(id.id()).unwrap(), Some(name));
        assert_eq!(resolved(s, name).unwrap(), ["0/p"]);
        assert!(resolved(s, gone).unwrap().is_empty());
    };
    let inverse = w.s.branches().revert_commit(adoption).unwrap();
    owns(&w.s, (first, holder), second);

    let who = w.s.principal();
    drop(w);
    disk.crash();
    let (home, _) = open_storage(&disk);
    let s = home.session(who).unwrap();
    owns(&s, (first, holder), second);
    s.branches()
        .revert_commit(inverse.commit().unwrap())
        .unwrap();
    owns(&s, (second, replacement), first);
}

/// The row a revert restores is written again, but it is the same occurrence
/// to the revert of an older commit. So is one whose fields changed since.
#[test]
fn stacked_rebirths_revert_newest_first() {
    let w = setup(&RamDisk::new(), &["p=first"]);
    let first = w.name(0, "p");
    let older = adopted(&w, &["", "p=second"]);
    let second = w.name(0, "p");
    let newer = adopted(&w, &["", "p=third"]);
    let third = w.name(0, "p");

    let revert = |commit| w.s.branches().revert_commit(commit);
    assert_eq!(refusal(revert(older)), "divergent emitted names");
    assert_eq!(w.name(0, "p"), third);
    revert(newer).unwrap();
    assert_eq!(w.name(0, "p"), second);
    w.s.act(Run::fresh(Arrange::one(ArrangeOp::SetShelfNumber {
        shelf: w.shelves[0],
        number: 7,
    })))
    .and_then(Acted::executed)
    .unwrap();
    revert(older).unwrap();
    assert_eq!(w.names(), BTreeMap::from([("7/p".into(), first)]));
    assert!(w.now(second).is_empty());
    assert!(w.now(third).is_empty());
}

/// Where the last plan is the one the gesture began with, nothing the
/// producer reads changes back. The revert must not report a handover.
#[test]
fn a_revert_that_leaves_the_replacement_in_its_slot_is_refused() {
    let split = "p<w#1 q<w#2";
    for (start, plans) in [
        (["w=root", split], ["w<p+q", split].as_slice()),
        (["p=first", "p"], &["", "p=second", "p"]),
    ] {
        let w = setup(&RamDisk::new(), &start[..1]);
        w.plan(&[(0, start[1])]).unwrap();
        let old = w.names();
        let adoption = adopted(&w, plans);
        let new = w.names();
        assert_ne!(old["0/p"], new["0/p"]);
        let reverted = w.s.branches().revert_commit(adoption);
        assert_eq!(refusal(reverted), "divergent emitted names");
        assert_eq!(w.s.pin().unwrap().commit(), adoption);
        assert_eq!(w.names(), new);
    }
}
