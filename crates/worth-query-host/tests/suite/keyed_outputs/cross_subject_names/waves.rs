//! A crate lands a wave before the shelf that reads it runs again, so one
//! commit can hold two plans of one shelf. Only the last one names parcels.
use super::*;

/// Gives shelves new plans and the first shelf a crate, in one commit.
pub(super) fn crated(w: &World, plans: &[(usize, &str)]) -> Result<(), Error> {
    crate_on(w, 0, plans)
}

pub(super) fn crate_on(w: &World, at: usize, plans: &[(usize, &str)]) -> Result<(), Error> {
    w.s.act::<Arrange, _>(Run::Fresh, w.s.principal(), None, |d| {
        for &(shelf, plan) in plans {
            d.set(w.shelves[shelf], Shelf::PARCELS, text(plan))?;
        }
        d.set(w.shelves[at], Shelf::CRATES, text("c=box"))
    })
    .and_then(Acted::executed)
    .map(drop)
}

#[test]
fn a_parcel_dropped_by_the_next_wave_is_no_parent_and_leaves_no_name() {
    let w = setup(&RamDisk::new(), &["", ""]);
    let brief = (0, "~brief=b ^stays=s");
    for next in ["x<brief#1 y<brief#2", "m<brief+stays"] {
        let refused = crated(&w, &[brief, (1, next)]);
        assert_eq!(refusal(refused), "missing prior key");
    }
    w.runs.lock().unwrap().clear();
    crated(&w, &[brief]).unwrap();
    assert_eq!(w.runs.lock().unwrap().get(&w.shelves[0].id()), Some(&2));
    let live: Vec<_> = parcels(&w.s).into_values().collect();
    assert_eq!(live, ["0/stays"]);
    // No retired `b` was recorded, so this one is new and not restored.
    let before = w.s.pin().unwrap();
    w.plan(&[(1, "late=b")]).unwrap();
    assert!(before
        .resolve_name(w.name(1, "late"), NameSelection::Exact)
        .is_err());
}

#[test]
fn the_last_wave_decides_which_side_a_shelf_continues() {
    let w = setup(&RamDisk::new(), &["w=first", ""]);
    let whole = w.name(0, "w");
    // The first wave alone would refuse: both shelves claim one side.
    crated(&w, &[(0, "~l<w#2 ^l<w#1"), (1, "r<w#2")]).unwrap();
    assert_eq!(w.now(whole), ["0/l", "1/r"]);
}

#[test]
fn a_parcel_dropped_only_by_the_last_wave_is_still_a_parent() {
    let w = setup(&RamDisk::new(), &["w=first", ""]);
    let whole = w.name(0, "w");
    crated(&w, &[(0, "~w=first ^l<w#1"), (1, "r<w#2")]).unwrap();
    assert_eq!(w.now(whole), ["0/l", "1/r"]);
}

#[test]
fn a_parcel_dropped_and_returned_within_one_commit_keeps_its_name() {
    let w = setup(&RamDisk::new(), &["w=first"]);
    let whole = w.name(0, "w");
    crated(&w, &[(0, "~other=o ^w=first")]).unwrap();
    assert_eq!(w.now(whole), ["0/w"]);
    assert_eq!(w.name(0, "w"), whole);
}

/// The crate drops the parcel a wave after its new shelf asks for it.
#[test]
fn a_parcel_dropped_only_by_the_last_wave_lands_where_a_draft_restored_it() {
    for (to, plan) in [(0, "~here=thing there=thing"), (1, "there=thing")] {
        let w = setup(&RamDisk::new(), &["~here=thing", ""]);
        let name = w.name(0, "here");
        let draft = w.fork();
        crated(&w, &[]).unwrap();
        w.plan(&[(to, plan)]).unwrap();
        w.s.branches().switch(MAIN).unwrap();
        w.diverge();
        w.land(draft);
        assert_eq!(w.name(to as u64, "there"), name);
        assert_eq!(w.now(name), [format!("{to}/there")]);
    }
}

fn compare_split_waves(w: &World) {
    let both = [(0, "a<w#1 b<w#2")];
    w.plan(&both).unwrap();
    let names = w.names();
    let lives = parcels(&w.s);
    w.plan(&[(0, "b<w#2")]).unwrap();
    w.runs.lock().unwrap().clear();
    crated(w, &[(0, "~other=o ^a<w#1 ^b<w#2")]).unwrap();
    assert_eq!(w.runs.lock().unwrap().get(&w.shelves[0].id()), Some(&2));
    assert_eq!(w.names(), names);
    assert_eq!(parcels(&w.s), lives);
}

#[test]
fn a_departing_split_sibling_prevents_theft_from_another_shelf() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second"]);
    w.plan(&[(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#2")]).unwrap();
    w.plan(&[(0, "b<w#2"), (1, "")]).unwrap();
    compare_split_waves(&w);
}

#[test]
fn a_departing_split_sibling_needs_no_retired_copy() {
    let w = setup(&RamDisk::new(), &["w=first"]);
    w.plan(&[(0, "a<w#1 b<w#2")]).unwrap();
    w.plan(&[(0, "b<w#2")]).unwrap();
    compare_split_waves(&w);
}

fn compare_pending_split(single: &str, waves: &str) {
    let w = setup(&RamDisk::new(), &["w=first"]);
    w.plan(&[(0, "a<w#1 b<w#2")]).unwrap();
    let b = w.name(0, "b");
    w.plan(&[(0, "")]).unwrap();
    w.plan(&[(0, single)]).unwrap();
    let names = w.names();
    let lives = parcels(&w.s);
    let resolved = w.now(b);
    w.plan(&[(0, "")]).unwrap();
    w.runs.lock().unwrap().clear();
    crated(&w, &[(0, waves)]).unwrap();
    assert_eq!(w.runs.lock().unwrap().get(&w.shelves[0].id()), Some(&2));
    assert_eq!(w.names(), names);
    assert_eq!(parcels(&w.s), lives);
    assert_eq!(w.now(b), resolved);
}

#[test]
fn a_pending_split_can_drop_one_side_before_settlement() {
    compare_pending_split("a<w#1", "~a<w#1 ~b<w#2 ^a<w#1");
}

#[test]
fn a_pending_split_can_disappear_before_an_unrelated_birth() {
    compare_pending_split("other=o", "~a<w#1 ~b<w#2 ^other=o");
}

#[test]
fn a_pending_split_can_rename_both_slots_before_settlement() {
    compare_pending_split("x<w#1 y<w#2", "~a<w#1 ~b<w#2 ^x<w#1 ^y<w#2");
}

#[test]
fn a_pending_split_child_cannot_be_claimed_by_two_subjects() {
    let w = setup(&RamDisk::new(), &["w=first", ""]);
    w.plan(&[(0, "a<w#1 b<w#2")]).unwrap();
    let names = w.names();
    let lives = parcels(&w.s);
    w.plan(&[(0, "")]).unwrap();
    w.refuse(
        &[(0, "a<w#1"), (1, "c<w#1")],
        "multiple claims on a restored holder",
    );
    assert!(w.names().is_empty());
    w.plan(&[(0, "a<w#1 b<w#2")]).unwrap();
    assert_eq!(w.names(), names);
    assert_eq!(parcels(&w.s), lives);
}

fn compare_handoff(at: usize, borrow: bool) {
    let w = setup(&RamDisk::new(), &["w=first", ""]);
    let other = 1 - at;
    let (initial, single, waves, next) = if borrow {
        ("a<w#1 b<w#2 z=zed", "a<w#1", "a<w#1 ~z=zed", "z=zed")
    } else {
        ("a<w#1 b<w#2", "other=o", "~a<w#1 ^other=o", "c<w#1")
    };
    w.plan(&[(0, initial)]).unwrap();
    w.plan(&[(0, "")]).unwrap();
    w.plan(&[(at, single), (other, next)]).unwrap();
    let names = w.names();
    let lives = parcels(&w.s);
    w.plan(&[(0, ""), (1, "")]).unwrap();
    w.runs.lock().unwrap().clear();
    crate_on(&w, at, &[(at, waves), (other, next)]).unwrap();
    assert_eq!(w.runs.lock().unwrap().get(&w.shelves[at].id()), Some(&2));
    assert_eq!(w.names(), names);
    assert_eq!(parcels(&w.s), lives);
}

#[test]
fn a_pending_split_passes_to_the_second_shelf_after_a_drop() {
    compare_handoff(0, false);
}

#[test]
fn a_pending_split_stays_on_the_first_shelf_after_a_rival_drops() {
    compare_handoff(1, false);
}

#[test]
fn a_pending_split_survives_a_birth_borrowed_by_the_second_shelf() {
    compare_handoff(0, true);
}

#[test]
fn a_pending_split_survives_a_birth_borrowed_by_the_first_shelf() {
    compare_handoff(1, true);
}

#[test]
fn a_pending_split_still_refuses_rivals_after_both_waves() {
    let w = setup(&RamDisk::new(), &["w=first", ""]);
    w.plan(&[(0, "a<w#1 b<w#2")]).unwrap();
    w.plan(&[(0, "")]).unwrap();
    let before = w.s.pin().unwrap().commit();
    w.runs.lock().unwrap().clear();
    let result = crated(&w, &[(0, "~a<w#1 ^x<w#1"), (1, "c<w#1")]);
    assert_eq!(refusal(result), "multiple claims on a restored holder");
    assert_eq!(w.runs.lock().unwrap().get(&w.shelves[0].id()), Some(&2));
    assert_eq!(w.s.pin().unwrap().commit(), before);
    assert!(w.names().is_empty());
}
