//! A split carried without its source history retires on the receiving clock.
use super::super::{
    identity::vector, open, open_with_hook, run, setup, split, DeleteParcels, LotsHook, Role,
    SetArea, SplitOrdinal, SplitWithIntervene,
};
use worth_query_host::{Acted, NameSelection, ResolvedName, Run, SnapshotRead, MAIN};
use worth_query_open::RamDisk;
use worth_query_ops::{OpsReadExt, OpsSessionExt};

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
        run(&s, SetArea { parcel: root, area }).unwrap();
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
        run(
            &s,
            SetArea {
                parcel: root,
                area: 24,
            },
        )
        .unwrap();
        branches.cherry_pick(change).unwrap();
    }
    run(
        &s,
        DeleteParcels {
            parcels: worth_query_decl::BoundedVec::new(vec![a, b]).unwrap(),
        },
    )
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
        .act(Run::fresh(SetArea {
            parcel: root,
            area: 21,
        }))
        .and_then(Acted::executed)
        .unwrap();
    gesture
        .act(Run::fresh(SplitOrdinal {
            parent: parent.id(),
            role: Role::Side as u16,
            left_index: 1,
            left: a,
            right_index: 2,
            right: b,
        }))
        .and_then(Acted::executed)
        .unwrap();
    gesture.adopt(None).unwrap();
    assert_eq!(s.commit_log(None, 10).unwrap().records().len(), 2);
    run(
        &s,
        DeleteParcels {
            parcels: worth_query_decl::BoundedVec::new(vec![a, b]).unwrap(),
        },
    )
    .unwrap();
    assert_eq!(
        s.pin()
            .unwrap()
            .resolve_name(parent, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Retired { at_commit: 2 }
    );
}

#[test]
fn picked_revert_matches_the_landed_split_but_not_an_independent_split() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, a, b]) = setup(&home);
    let branches = s.branches();
    let independent = branches.create("independent").unwrap();
    let source = branches.create("source").unwrap();
    branches.switch(source).unwrap();
    for area in 21..24 {
        run(&s, SetArea { parcel: root, area }).unwrap();
    }
    let children = split(&s, parent, a, b, false);
    let change = s.pin().unwrap().commit();
    assert_eq!(s.commit_log(None, 10).unwrap().records().len(), 5);
    branches.revert_commit(change).unwrap();
    let inverse = s.pin().unwrap().commit();

    // The same holders but a different successor must still conflict.
    branches.switch(independent).unwrap();
    let other = run(
        &s,
        SplitOrdinal {
            parent: parent.id(),
            role: Role::Side as u16,
            left_index: 1,
            left: a,
            right_index: 2,
            right: b,
        },
    )
    .unwrap();
    assert_ne!(other[1], children[1]);
    let head = s.pin().unwrap().commit();
    assert!(matches!(branches.cherry_pick(inverse),
        Err(ref __e) if __e.code() == "REL_MERGE_CONFLICTS"));
    assert_eq!(s.pin().unwrap().commit(), head);
    assert_eq!(s.pin().unwrap().name_of(b.id()).unwrap(), Some(other[1]));

    branches.switch(MAIN).unwrap();
    branches.cherry_pick(change).unwrap();
    let landed = s.pin().unwrap();
    assert_eq!(s.commit_log(None, 10).unwrap().records().len(), 2);
    assert_eq!(landed.name_of(a.id()).unwrap(), Some(children[0]));
    branches.cherry_pick(inverse).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.name_of(root.id()).unwrap(), Some(parent));
    assert_eq!(pin.row(root).unwrap().area, 20);
    for (row, name) in [a, b].into_iter().zip(children) {
        assert_eq!(pin.name_of(row.id()).unwrap(), None);
        assert!(pin.verify_name(name.id().to_bytes()).is_err());
        assert_eq!(landed.name_of(row.id()).unwrap(), Some(name));
    }
}

#[test]
fn a_keyed_split_retries_when_an_unrelated_commit_moves_the_retirement_clock() {
    let hook = LotsHook::default();
    let home = open_with_hook(&RamDisk::new(), hook.clone());
    let (s, parent, [_, a, b]) = setup(&home);
    hook.insert_once(home.clone(), s.principal(), 50);
    let key = worth_query_host::RunKey::unbounded([7; 32]).with_request([9; 32]);
    s.act(
        Run::fresh(SplitWithIntervene {
            parent: parent.id(),
            left_index: 1,
            left: a,
            right_index: 2,
            right: b,
        })
        .with_request_key(key),
    )
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(hook.attempts(), 2);
    run(
        &s,
        DeleteParcels {
            parcels: worth_query_decl::BoundedVec::new(vec![a, b]).unwrap(),
        },
    )
    .unwrap();
    assert_eq!(
        s.pin()
            .unwrap()
            .resolve_name(parent, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Retired { at_commit: 3 }
    );
}
