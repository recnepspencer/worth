//! Identity and conflicts across independent executions of the same split.

use worth_id::{Derivation, Domain};
use worth_query_decl::EntityId;
use worth_query_host::{NameSelection, ResolvedName, Side, SnapshotRead, MAIN};
use worth_query_open::RamDisk;
use worth_query_ops::OpsReadExt;

use super::{
    open, ordinal, run, setup, split, DeleteParcels, InsertPair, InsertParcel, Names, Role, Row,
    SetArea, SplitInsertOne, SplitInsertPair, SplitOrdinal, HIGH,
};

pub(super) fn vector(name: &str) -> Vec<u8> {
    let lean = include_str!("../../../../../proofs/lean/relational/TypedSplit.lean");
    let (_, vector) = lean
        .split_once(&format!("def {name} : Bytes := ["))
        .unwrap();
    vector
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|n| n.trim().parse().unwrap())
        .collect()
}

// Lean uses 1-based symbolic holder ids. Production sorts by name, so
// compare the disclosed sets in symbolic order without dropping duplicates.
fn symbolic_holders(ids: Vec<EntityId>, rows: &[Row]) -> Vec<u8> {
    let mut held: Vec<_> = ids
        .into_iter()
        .map(|id| {
            let at = rows.iter().position(|row| row.id() == id).unwrap();
            u8::try_from(at + 1).unwrap()
        })
        .collect();
    held.sort_unstable();
    held
}

pub(super) fn answer(result: ResolvedName<EntityId>, rows: &[Row]) -> Vec<u8> {
    let (tag, ids) = match result {
        ResolvedName::Retired { .. } => (0, vec![]),
        ResolvedName::Exact(id) => (1, vec![id]),
        ResolvedName::Ambiguous { candidates } => (2, candidates),
        ResolvedName::Plural(_) => panic!("exact selection returned a plural"),
    };
    let mut bytes = vec![tag];
    bytes.extend(symbolic_holders(ids, rows));
    bytes
}

#[test]
fn full_column_and_parent_match_the_lean_child_preimage() {
    let bytes = vector("splitVector");
    let expected = Derivation::new(Domain::PersistentName)
        .fixed(&bytes)
        .finish();
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let children = split(&s, parent, a, b, false);
    assert_eq!(children[1].id().to_bytes(), expected);
    let pin = s.pin().unwrap();
    assert_eq!(
        pin.resolve_side::<Names, _>(children[1], Role::Side, &ordinal(1))
            .unwrap(),
        ResolvedName::Ambiguous {
            candidates: vec![b.id()]
        }
    );
    // The holder's allocation and the ordering of its siblings are absent
    // from the vector. A fresh home allocates different holders.
    let other = open(&RamDisk::new());
    let (s, parent, [_, _, _]) = setup(&other);
    let (other_children, _, _) = run(
        &s,
        SplitInsertPair {
            parent: parent.id(),
            role: Role::Side as u16,
            left_area: 11,
            left_index: HIGH,
            right_area: 9,
            right_index: 1,
        },
    )
    .unwrap();
    assert_eq!(other_children, [children[1], children[0]]);
}

#[test]
fn a_different_split_is_a_conflict_and_cannot_publish_mixed_children() {
    let (mut merged, mut index) = resolve_divergence(Side::Source);
    let (target, holders) = resolve_divergence(Side::Target);
    merged.extend(target);
    index.extend(holders);
    assert_eq!(merged, vector("mergeVector"));
    assert_eq!(index, vector("indexVector"));
}

fn resolve_divergence(side: Side) -> (Vec<u8>, Vec<u8>) {
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let fork = s.branches().create("other").unwrap();
    s.branches().switch(fork).unwrap();
    let (other, c, d) = run(
        &s,
        SplitInsertPair {
            parent: parent.id(),
            role: Role::End as u16,
            left_area: 10,
            left_index: 1,
            right_area: 10,
            right_index: HIGH,
        },
    )
    .unwrap();
    s.branches().switch(MAIN).unwrap();
    let accepted = split(&s, parent, a, b, false);
    assert_ne!(accepted[0], other[0]);
    let head = s.pin().unwrap().commit();
    let refused = s.branches().merge_branch(fork, None, None);
    assert!(matches!(refused, Err(ref __e) if __e.code() == "REL_MERGE_CONFLICTS"));
    let pin = s.pin().unwrap();
    assert_eq!(pin.commit(), head);
    assert_eq!(pin.name_of(a.id()).unwrap(), Some(accepted[0]));
    assert!(pin.verify_name(other[0].id().to_bytes()).is_err());

    let branches = s.branches();
    let preview = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert_eq!(preview.conflicts().len(), 1);
    let conflict = &preview.conflicts()[0];
    assert!(matches!(conflict, worth_query_host::Conflict::Name { .. }));
    let mut plan = preview.clone_merge().unwrap();
    plan.resolve(conflict, side).unwrap();
    let resolved = {
        let mut _r = plan.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    assert!(resolved.conflicts().is_empty());
    branches
        .ref_transaction()
        .unwrap()
        .land(plan.clone_merge().unwrap(), None)
        .unwrap();
    let pin = s.pin().unwrap();
    let symbols = [
        (accepted[0], 17),
        (accepted[1], 91),
        (other[0], 8),
        (other[1], 9),
    ];
    let index = [a, b, c, d].map(|row| {
        pin.name_of(row.id()).unwrap().map_or(0, |held| {
            symbols.iter().find(|(name, _)| *name == held).unwrap().1
        })
    });
    let (kept, removed) = match side {
        Side::Target => ((accepted, [a, b], Role::Side), (other, [c, d])),
        Side::Source => ((other, [c, d], Role::End), (accepted, [a, b])),
    };
    let (names, holders, role) = kept;
    for ((name, row), n) in names.into_iter().zip(holders).zip([1, HIGH]) {
        assert_eq!(pin.name_of(row.id()).unwrap(), Some(name));
        assert_eq!(
            pin.resolve_side::<Names, _>(parent, role, &ordinal(n))
                .unwrap(),
            ResolvedName::Exact(row.id())
        );
    }
    for (name, row) in removed.0.into_iter().zip(removed.1) {
        assert!(pin.exists(row).unwrap());
        assert_eq!(pin.name_of(row.id()).unwrap(), None);
        assert!(pin.verify_name(name.id().to_bytes()).is_err());
    }
    let ResolvedName::Plural(all) = pin
        .resolve_name(parent, NameSelection::AllDescendants)
        .unwrap()
    else {
        panic!("resolved split must retain exactly one pair")
    };
    (symbolic_holders(all, &[a, b, c, d]), index.to_vec())
}

#[test]
fn one_sided_split_arrives_on_a_diverged_target() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, a, b]) = setup(&home);
    let fork = s.branches().create("split").unwrap();
    s.branches().switch(fork).unwrap();
    let children = split(&s, parent, a, b, false);
    s.branches().switch(MAIN).unwrap();
    run(
        &s,
        SetArea {
            parcel: root,
            area: 21,
        },
    )
    .unwrap();
    s.branches().merge_branch(fork, None, None).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.row(root).unwrap().area, 21);
    assert_eq!(pin.name_of(b.id()).unwrap(), Some(children[1]));
    assert_eq!(
        pin.resolve_name(children[0], NameSelection::Exact).unwrap(),
        ResolvedName::Exact(a.id())
    );
    assert_eq!(
        pin.resolve_side::<Names, _>(parent, Role::Side, &ordinal(HIGH))
            .unwrap(),
        ResolvedName::Exact(b.id())
    );
}

#[test]
fn an_authored_label_selects_a_sibling_before_following_its_lineage() {
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let children = run(
        &s,
        SplitOrdinal {
            parent: parent.id(),
            role: Role::Side as u16,
            left_index: 17,
            left: a,
            right_index: 91,
            right: b,
        },
    )
    .unwrap();
    let (_, c, d) = run(
        &s,
        SplitInsertPair {
            parent: children[1].id(),
            role: Role::Side as u16,
            left_area: 5,
            left_index: 17,
            right_area: 6,
            right_index: 42,
        },
    )
    .unwrap();
    let side = |name, index| {
        s.pin()
            .unwrap()
            .resolve_side::<Names, _>(name, Role::Side, &ordinal(index))
            .unwrap()
    };
    let mut observed = Vec::new();
    let mut record = |name, n| observed.extend(answer(side(name, n), &[a, b, c, d]));
    record(parent, 17);
    record(children[1], 17);
    record(parent, 91);
    assert!(matches!(side(parent, 42), ResolvedName::Ambiguous { .. }));
    run(
        &s,
        DeleteParcels {
            parcels: worth_query_decl::BoundedVec::new(vec![a]).unwrap(),
        },
    )
    .unwrap();
    record(parent, 17);
    record(children[1], 17);
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    record(parent, 17);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    record(parent, 17);
    assert_eq!(observed, vector("historyVector"));
}

#[test]
fn choosing_a_split_preserves_shared_children_and_removes_the_losing_subtree() {
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let fork = s.branches().create("short").unwrap();
    s.branches().switch(fork).unwrap();
    let (other, c) = run(
        &s,
        SplitInsertOne {
            parent: parent.id(),
            left_index: 1,
            left: a,
            right_index: 2,
            right_area: 10,
        },
    )
    .unwrap();
    s.branches().switch(MAIN).unwrap();
    let local = split(&s, parent, a, b, false);
    assert_eq!(local[0], other[0]);
    let (d, e) = run(
        &s,
        InsertPair {
            scope: None,
            a: 3,
            b: 4,
        },
    )
    .unwrap();
    let nested = split(&s, local[1], d, e, true);
    let branches = s.branches();
    let preview = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    let mut plan = preview.clone_merge().unwrap();
    for conflict in preview.conflicts() {
        plan.resolve(conflict, Side::Source).unwrap();
    }
    branches
        .ref_transaction()
        .unwrap()
        .land(plan.clone_merge().unwrap(), None)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.name_of(a.id()).unwrap(), Some(other[0]));
    assert_eq!(pin.name_of(c.id()).unwrap(), Some(other[1]));
    for row in [b, d, e] {
        assert_eq!(pin.name_of(row.id()).unwrap(), None);
    }
    for name in [local[1], nested[0], nested[1]] {
        assert!(pin.verify_name(name.id().to_bytes()).is_err());
    }
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    let restored = s.pin().unwrap();
    assert_eq!(restored.name_of(e.id()).unwrap(), Some(nested[0]));
    assert_eq!(restored.name_of(d.id()).unwrap(), Some(nested[1]));
}

#[test]
fn overlapping_splits_are_one_choice_on_the_parent_holder() {
    let mut observed = Vec::new();
    for side in [Side::Source, Side::Target] {
        let home = open(&RamDisk::new());
        let (s, parent, [root, a, b]) = setup(&home);
        let c = run(
            &s,
            InsertParcel {
                scope: None,
                area: 10,
            },
        )
        .unwrap();
        let branches = s.branches();
        let fork = branches.create("overlap").unwrap();
        branches.switch(fork).unwrap();
        let incoming = run(
            &s,
            SplitOrdinal {
                parent: parent.id(),
                role: Role::Side as u16,
                left_index: 1,
                left: c,
                right_index: 2,
                right: b,
            },
        )
        .unwrap();
        branches.switch(MAIN).unwrap();
        let local = split(&s, parent, a, b, false);
        let preview = branches
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .unwrap();
        assert_eq!(preview.conflicts().len(), 1);
        let conflict = &preview.conflicts()[0];
        assert_eq!(conflict.entity(), root.id());
        let mut plan = preview.clone_merge().unwrap();
        plan.resolve(conflict, side).unwrap();
        let preview = {
            let mut _r = plan.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        assert!(preview.with_candidate(|_| Ok(())).is_ok());
        branches
            .ref_transaction()
            .unwrap()
            .land(plan.clone_merge().unwrap(), None)
            .unwrap();
        let pin = s.pin().unwrap();
        let (names, first, unclaimed) = match side {
            Side::Source => (incoming, c, a),
            Side::Target => (local, a, c),
        };
        assert_eq!(pin.name_of(unclaimed.id()).unwrap(), None);
        assert_eq!(pin.name_of(first.id()).unwrap(), Some(names[0]));
        assert_eq!(pin.name_of(b.id()).unwrap(), Some(names[1]));
        let second = match side {
            Side::Source => 2,
            Side::Target => HIGH,
        };
        for n in [1, second] {
            let ResolvedName::Exact(id) = pin
                .resolve_side::<Names, _>(parent, Role::Side, &ordinal(n))
                .unwrap()
            else {
                panic!("each selected label must resolve to one holder")
            };
            observed.extend(symbolic_holders(vec![id], &[a, b, c]));
        }
    }
    assert_eq!(observed, vector("overlapVector"));
}

mod repeat;
mod review;
