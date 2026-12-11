//! A split carried without its source history retires on the receiving clock.
use super::super::{
    edit, identity::vector, open, ordinal, setup, split, Edit, Names, Parcel, Role,
};
use worth_query_host::{Acted, NameSelection, RamDisk, ResolvedName, Run, MAIN};

#[test]
fn cherry_picked_split_retires_once_at_the_target_clock() {
    let (source, first) = picked(false);
    let (_, repeated) = picked(true);
    assert_eq!(vec![source, first, repeated], vector("clockVector"));
}

fn picked(repeat: bool) -> (u8, u8) {
    let home = open(&RamDisk::new());
    let (s, parent, [root, a, b]) = setup(&home);
    let branches = s.branches();
    let fork = branches.create("ahead").unwrap();
    branches.switch(fork).unwrap();
    for area in 21..24 {
        edit(&s, |w| w.set(root, Parcel::AREA, area)).unwrap();
    }
    split(&s, parent, a, b, false);
    let change = s.pin().unwrap().commit();
    let source = s.commit_log(None, 10).unwrap().records().len();
    branches.switch(MAIN).unwrap();
    branches.cherry_pick(change).unwrap();
    let landing = s.commit_log(None, 10).unwrap().records().len();
    assert!(source > landing);
    // Reapplying the same split must leave the original retirement intact.
    if repeat {
        edit(&s, |w| w.set(root, Parcel::AREA, 24)).unwrap();
        branches.cherry_pick(change).unwrap();
    }
    edit(&s, |w| {
        w.delete(a)?;
        w.delete(b)
    })
    .unwrap();
    let ResolvedName::Retired { at_commit } = s
        .pin()
        .unwrap()
        .resolve_name(parent, NameSelection::Exact)
        .unwrap()
    else {
        panic!("both children are retired");
    };
    assert_eq!(at_commit, u64::try_from(landing).unwrap());
    (
        u8::try_from(source).unwrap(),
        u8::try_from(at_commit).unwrap(),
    )
}

#[test]
fn adopted_split_retires_at_the_single_parent_commit() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, a, b]) = setup(&home);
    let gesture = s.begin_gesture().unwrap();
    gesture
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |w| {
            w.set(root, Parcel::AREA, 21)
        })
        .and_then(Acted::executed)
        .unwrap();
    gesture
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |w| {
            w.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(1), a), (ordinal(2), b)])
        })
        .and_then(Acted::executed)
        .unwrap();
    gesture.adopt().unwrap();
    assert_eq!(s.commit_log(None, 10).unwrap().records().len(), 2);
    edit(&s, |w| {
        w.delete(a)?;
        w.delete(b)
    })
    .unwrap();
    assert_eq!(
        s.pin()
            .unwrap()
            .resolve_name(parent, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Retired { at_commit: 2 }
    );
}
