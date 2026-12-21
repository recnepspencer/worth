use super::landings::{beside, landings};
use super::*;

#[test]
fn adopting_a_reborn_slot_keeps_its_new_name() {
    let w = setup(&RamDisk::new(), &["p=first"]);
    let first = w.name(0, "p");
    let gesture = w.s.begin_gesture().unwrap();
    w.redraft(&gesture, &[], &[(0, "")]).unwrap();
    w.redraft(&gesture, &[], &[(0, "p=second")]).unwrap();
    let second = named(&gesture.pin().unwrap())["0/p"];
    assert_ne!(first, second);
    gesture.adopt().unwrap();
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
    gesture.adopt().unwrap();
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
    w.home.checkpoint().unwrap();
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
    assert_eq!(refusal(gesture.adopt()), "divergent emitted names");
    assert_eq!(w.s.pin().unwrap().commit(), before);
    assert_eq!(w.name(0, "p"), first);
}
