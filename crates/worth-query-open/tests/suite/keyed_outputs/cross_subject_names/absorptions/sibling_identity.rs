use super::*;

#[test]
fn live_sibling_disambiguates_split_child_restoration_when_another_subject_shares_key() {
    for first in [0, 1] {
        let w = setup(&RamDisk::new(), &["w=first", "w=second"]);
        let plans = [(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#2")];
        w.plan(&plans).unwrap();
        let names = w.names();
        let lives = parcels(&w.s);
        w.plan(&[(0, "b<w#2"), (1, "d<w#2")]).unwrap();
        w.plan(&[plans[first]]).unwrap();
        let (back, suppressed) = if first == 0 {
            ("0/a", "1/c")
        } else {
            ("1/c", "0/a")
        };
        assert_eq!(w.names()[back], names[back]);
        assert!(w.now(names[suppressed]).is_empty());
        w.plan(&plans).unwrap();
        assert_eq!(w.names(), names);
        assert_eq!(parcels(&w.s), lives);
    }
}

#[test]
fn migrating_sides_must_share_one_parent_and_respect_local_siblings() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second", ""]);
    w.plan(&[(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#3")]).unwrap();
    let first = w.parcel(1, "c");
    let third = w.parcel(1, "d");
    let names = w.names();
    w.plan(&[(0, "b<w#2"), (1, "")]).unwrap();
    // The local sibling belongs to a parent that never had side 3.
    w.refuse(&[(0, "b<w#2 x<w#3")], "missing prior key");
    // Only the second parent can supply both sides to the empty shelf.
    w.plan(&[(2, "x<w#1 y<w#3")]).unwrap();
    assert_eq!(w.parcel(2, "x"), first);
    assert_eq!(w.name(2, "x"), names["1/c"]);
    assert_eq!(w.parcel(2, "y"), third);
    assert_eq!(w.name(2, "y"), names["1/d"]);
    assert!(w.now(names["0/a"]).is_empty());
}

#[test]
fn a_parent_still_held_on_another_subject_precludes_restoration() {
    let w = setup(&RamDisk::new(), &["w=first", ""]);
    w.plan(&[(0, "a<w#1 b<w#2")]).unwrap();
    let old = w.names();
    w.plan(&[(0, ""), (1, "w=second")]).unwrap();
    let second = w.parcel(1, "w");
    w.refuse(&[(0, "a<w#1 b<w#2")], "missing prior key");
    assert_eq!(w.parcel(1, "w"), second);
    assert!(old.values().all(|&name| w.now(name).is_empty()));
}

#[test]
fn an_equal_live_side_of_another_parent_is_not_a_sibling() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second", ""]);
    w.plan(&[(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#2")]).unwrap();
    let first = w.parcel(0, "a");
    let other = w.parcel(1, "c");
    w.plan(&[(0, "b<w#2"), (1, "c<w#1")]).unwrap();
    w.plan(&[(2, "x<w#1")]).unwrap();
    assert_eq!(w.parcel(2, "x"), first);
    assert_eq!(w.parcel(1, "c"), other);
}

#[test]
fn a_remote_split_cannot_veto_the_only_retired_lives_of_another_subject() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second"]);
    let split = [(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#2")];
    w.plan(&split).unwrap();
    let names = w.names();
    let lives = parcels(&w.s);
    w.plan(&[(1, "")]).unwrap();
    assert!(w.now(names["1/c"]).is_empty());
    assert!(w.now(names["1/d"]).is_empty());
    w.plan(&[split[1]]).unwrap();
    assert_eq!(w.names(), names);
    assert_eq!(parcels(&w.s), lives);
}

#[test]
fn competing_remote_parents_cannot_veto_a_unique_retired_side() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second", ""]);
    w.plan(&[(0, "a<w#1"), (2, "e<w#2")]).unwrap();
    w.plan(&[(1, "c<w#1 d<w#2")]).unwrap();
    let names = w.names();
    let lives = parcels(&w.s);
    w.plan(&[(0, "")]).unwrap();
    assert!(w.now(names["0/a"]).is_empty());
    w.plan(&[(0, "a<w#1")]).unwrap();
    assert_eq!(w.names(), names);
    assert_eq!(parcels(&w.s), lives);
}

#[test]
fn changing_remote_siblings_never_resolves_an_ambiguous_request() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second", "w=third", ""]);
    w.plan(&[(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#5"), (2, "e<w#3 f<w#4")])
        .unwrap();
    w.plan(&[(0, "b<w#2"), (1, "d<w#5")]).unwrap();
    w.refuse(&[(3, "x<w#1")], "ambiguous split parent");
    w.plan(&[(0, ""), (1, "")]).unwrap();
    w.refuse(&[(3, "x<w#1")], "ambiguous split parent");
    // Sides 2 and 5 each have a unique retired match, but no common parent.
    w.refuse(&[(3, "x<w#2 y<w#5")], "missing prior key");
    w.plan(&[(0, "b<w#2")]).unwrap();
    w.refuse(&[(3, "x<w#1")], "ambiguous split parent");
}

#[test]
fn co_requested_sides_restore_one_parent_and_leave_the_other_split_intact() {
    for (first, second) in [(0, 1), (1, 0)] {
        let mut plans = ["", ""];
        plans[first] = "w=first";
        plans[second] = "w=second";
        let w = setup(&RamDisk::new(), &plans);
        let split = [(first, "a<w#1 b<w#2"), (second, "c<w#1 d<w#2")];
        w.plan(&split).unwrap();
        let names = w.names();
        let lives = parcels(&w.s);
        let a = w.parcel(first as u64, "a");
        let c = w.parcel(second as u64, "c");
        w.plan(&[(first, "b<w#2"), (second, "")]).unwrap();
        w.plan(&[split[1]]).unwrap();
        assert_ne!(
            w.parcel(second as u64, "c"),
            a,
            "{second}/c stole the life of {first}/a instead of restoring {c:?}"
        );
        assert_eq!(w.parcel(second as u64, "c"), c);
        assert!(w.now(names[&format!("{first}/a")]).is_empty());
        w.plan(&[split[0]]).unwrap();
        assert_eq!(w.names(), names);
        assert_eq!(parcels(&w.s), lives);
    }
}

#[test]
fn a_remote_sibling_cannot_decide_between_two_retired_sides() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second"]);
    w.plan(&[(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#2")]).unwrap();
    w.plan(&[(0, "b<w#2"), (1, "")]).unwrap();
    w.refuse(&[(1, "c<w#1")], "ambiguous split parent");
}
