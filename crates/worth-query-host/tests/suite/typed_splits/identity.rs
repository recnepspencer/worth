//! Identity and conflicts across independent executions of the same split.

use worth_id::{Derivation, Domain};
use worth_query_host::{
    ConflictKind, EntityId, Error, NameSelection, RamDisk, ResolvedName, Side, MAIN,
};

use super::{edit, open, ordinal, setup, split, Names, Parcel, Role, Row, HIGH};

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
    let other_children = edit(&s, |w| {
        let c = w.insert(Parcel { area: 11 })?;
        let d = w.insert(Parcel { area: 9 })?;
        w.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(HIGH), c), (ordinal(1), d)])
    })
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
    let (other, c, d) = edit(&s, |w| {
        let c = w.insert(Parcel { area: 10 })?;
        let d = w.insert(Parcel { area: 10 })?;
        Ok((
            w.split_entity::<Names, _>(parent, Role::End, &[(ordinal(1), c), (ordinal(HIGH), d)])?,
            c,
            d,
        ))
    })
    .unwrap();
    s.branches().switch(MAIN).unwrap();
    let accepted = split(&s, parent, a, b, false);
    assert_ne!(accepted[0], other[0]);
    let head = s.pin().unwrap().commit();
    let refused = s.branches().merge_branch(fork, None, None, None);
    assert!(
        matches!(refused, Err(Error::Relational(inner)) if matches!(*inner,
        worth_relational::Error::MergeConflicts { conflicts: 1 }))
    );
    let pin = s.pin().unwrap();
    assert_eq!(pin.commit(), head);
    assert_eq!(pin.name_of(a.id()).unwrap(), Some(accepted[0]));
    assert!(pin.verify_name(other[0].id().to_bytes()).is_err());

    let branches = s.branches();
    let preview = branches.preview_merge(fork, None).unwrap();
    assert_eq!(preview.conflicts().len(), 1);
    let conflict = &preview.conflicts()[0];
    assert_eq!(conflict.kind(), ConflictKind::Naming);
    let mut plan = preview.resolutions();
    preview.choose_edge(&mut plan, conflict, side).unwrap();
    let resolved = branches.preview_merge(fork, Some(&plan)).unwrap();
    assert!(resolved.conflicts().is_empty());
    branches
        .merge_branch(fork, Some(&plan), Some(resolved.digest()), None)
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
    edit(&s, |w| w.set(root, Parcel::AREA, 21)).unwrap();
    s.branches().merge_branch(fork, None, None, None).unwrap();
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
    let children = edit(&s, |w| {
        w.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(17), a), (ordinal(91), b)])
    })
    .unwrap();
    let (c, d) = edit(&s, |w| {
        let c = w.insert(Parcel { area: 5 })?;
        let d = w.insert(Parcel { area: 6 })?;
        w.split_entity::<Names, _>(
            children[1],
            Role::Side,
            &[(ordinal(17), c), (ordinal(42), d)],
        )?;
        Ok((c, d))
    })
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
    edit(&s, |w| w.delete(a)).unwrap();
    record(parent, 17);
    record(children[1], 17);
    s.history().undo(&s.expected_head().unwrap()).unwrap();
    record(parent, 17);
    s.history().redo(&s.expected_head().unwrap()).unwrap();
    record(parent, 17);
    assert_eq!(observed, vector("historyVector"));
}

#[test]
fn choosing_a_split_preserves_shared_children_and_removes_the_losing_subtree() {
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let fork = s.branches().create("short").unwrap();
    s.branches().switch(fork).unwrap();
    let (other, c) = edit(&s, |w| {
        let c = w.insert(Parcel { area: 10 })?;
        Ok((
            w.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(1), a), (ordinal(2), c)])?,
            c,
        ))
    })
    .unwrap();
    s.branches().switch(MAIN).unwrap();
    let local = split(&s, parent, a, b, false);
    assert_eq!(local[0], other[0]);
    let (d, e) = edit(&s, |w| {
        Ok((w.insert(Parcel { area: 3 })?, w.insert(Parcel { area: 4 })?))
    })
    .unwrap();
    let nested = split(&s, local[1], d, e, true);
    let branches = s.branches();
    let preview = branches.preview_merge(fork, None).unwrap();
    let mut plan = preview.resolutions();
    for conflict in preview.conflicts() {
        preview
            .choose_edge(&mut plan, conflict, Side::Source)
            .unwrap();
    }
    branches
        .merge_branch(fork, Some(&plan), None, None)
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
    s.history().undo(&s.expected_head().unwrap()).unwrap();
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
        let c = edit(&s, |w| w.insert(Parcel { area: 10 })).unwrap();
        let branches = s.branches();
        let fork = branches.create("overlap").unwrap();
        branches.switch(fork).unwrap();
        let incoming = edit(&s, |w| {
            w.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(1), c), (ordinal(2), b)])
        })
        .unwrap();
        branches.switch(MAIN).unwrap();
        let local = split(&s, parent, a, b, false);
        let preview = branches.preview_merge(fork, None).unwrap();
        assert_eq!(preview.conflicts().len(), 1);
        let conflict = &preview.conflicts()[0];
        assert_eq!(conflict.entity(), root.id());
        let mut plan = preview.resolutions();
        preview.choose_edge(&mut plan, conflict, side).unwrap();
        let preview = branches.preview_merge(fork, Some(&plan)).unwrap();
        assert!(preview.landed().is_some());
        branches
            .merge_branch(fork, Some(&plan), Some(preview.digest()), None)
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

#[test]
fn a_review_can_save_the_holder_collision_exposed_by_choosing_a_split() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let (s, parent, [root, a, b]) = setup(&home);
    let who = s.principal();
    let w = edit(&s, |draft| draft.insert(Parcel { area: 10 })).unwrap();
    let branches = s.branches();
    let source = branches.create("incoming").unwrap();
    branches.switch(source).unwrap();
    let incoming = edit(&s, |draft| {
        draft.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(1), w), (ordinal(2), b)])
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    split(&s, parent, a, b, false);
    edit(&s, |draft| draft.name_entity(w, "lot.names", b"local")).unwrap();

    let first = branches.preview_merge(source, None).unwrap();
    let mut choices = first.resolutions();
    assert_eq!(first.conflicts().len(), 1);
    assert_eq!(first.conflicts()[0].entity(), root.id());
    first
        .choose_edge(&mut choices, &first.conflicts()[0], Side::Source)
        .unwrap();
    let second = branches.preview_merge(source, Some(&choices)).unwrap();
    assert_eq!(second.conflicts().len(), 1);
    let collision = &second.conflicts()[0];
    assert_eq!(collision.kind(), ConflictKind::HolderCollision);
    assert_eq!(collision.entity(), w.id());
    let mut choices = second.resolutions();
    second
        .choose_edge(&mut choices, collision, Side::Source)
        .unwrap();
    let complete = branches.preview_merge(source, Some(&choices)).unwrap();
    assert!(complete.conflicts().is_empty());
    let digest = complete.digest();
    branches
        .save_merge_review_choices(source, &choices, digest)
        .unwrap();
    drop((first, second, complete, s, home));

    let home = open(&disk);
    let s = home.session(who).unwrap();
    let branches = s.branches();
    let draft = branches.resume_merge_review(source).unwrap().unwrap();
    let (saved, expected) = (draft.resolutions(), draft.digest());
    assert_eq!(expected, digest);
    assert_eq!(
        branches
            .preview_merge(source, Some(&saved))
            .unwrap()
            .digest(),
        digest
    );
    branches
        .merge_branch(source, Some(&saved), Some(expected), None)
        .unwrap();
    assert_eq!(s.pin().unwrap().name_of(w.id()).unwrap(), Some(incoming[0]));
}

#[test]
fn changing_a_split_descendant_reopens_the_parent_choice() {
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let branches = s.branches();
    let fork = branches.create("alternate").unwrap();
    split(&s, parent, a, b, false);
    branches.switch(fork).unwrap();
    let incoming = edit(&s, |w| {
        let c = w.insert(Parcel { area: 7 })?;
        let d = w.insert(Parcel { area: 13 })?;
        w.split_entity::<Names, _>(parent, Role::End, &[(ordinal(8), c), (ordinal(9), d)])
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    let old = branches.preview_merge(fork, None).unwrap();
    let mut choices = old.resolutions();
    old.choose_edge(
        &mut choices,
        old.edge_conflicts().next().unwrap(),
        Side::Target,
    )
    .unwrap();
    branches.switch(fork).unwrap();
    let (e, f) = edit(&s, |w| {
        Ok((w.insert(Parcel { area: 2 })?, w.insert(Parcel { area: 5 })?))
    })
    .unwrap();
    split(&s, incoming[0], e, f, false);
    branches.switch(MAIN).unwrap();
    let now = branches.preview_merge(fork, None).unwrap();
    let mut carried = now.carry(&old, &choices).unwrap();
    assert_eq!(carried.reopened.edges.len(), 1);
    let question = &carried.reopened.edges[0];
    assert_eq!(now.chosen_edge(&carried.choices, question).unwrap(), None);
    now.choose_edge(&mut carried.choices, question, Side::Source)
        .unwrap();
}
