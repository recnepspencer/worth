//! A losing split can change again after its first merge became a base.

use worth_query_host::{
    ConflictKind, NameSelection, PinnedSnapshot, RamDisk, ResolvedName, Side, MAIN,
};

use super::super::{edit, open, ordinal, setup, split, Lots, Names, Parcel, Role};
use super::{symbolic_holders, vector};

#[test]
fn a_changed_rejected_child_reopens_the_enclosing_split() {
    let mut observed = repeat(Side::Source);
    observed.extend(repeat(Side::Target));
    assert_eq!(observed, vector("repeatVector"));
}

fn repeat(side: Side) -> Vec<u8> {
    let disk = RamDisk::new();
    let home = open(&disk);
    let (s, parent, [root, a, b]) = setup(&home);
    let branches = s.branches();
    let fork = branches.create("alternate").unwrap();
    let local = split(&s, parent, a, b, false);
    branches.switch(fork).unwrap();
    let (incoming, c, d) = edit(&s, |w| {
        let c = w.insert(Parcel { area: 7 })?;
        let d = w.insert(Parcel { area: 13 })?;
        let names =
            w.split_entity::<Names, _>(parent, Role::End, &[(ordinal(8), c), (ordinal(9), d)])?;
        Ok((names, c, d))
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    let initial = branches.preview_merge(fork, None).unwrap();
    let mut plan = initial.resolutions();
    initial
        .choose_edge(&mut plan, &initial.conflicts()[0], Side::Target)
        .unwrap();
    branches
        .merge_branch(fork, Some(&plan), None, None)
        .unwrap();
    assert_eq!(s.pin().unwrap().name_of(c.id()).unwrap(), None);
    branches.switch(fork).unwrap();
    let (e, f) = edit(&s, |w| {
        Ok((w.insert(Parcel { area: 2 })?, w.insert(Parcel { area: 5 })?))
    })
    .unwrap();
    let nested = split(&s, incoming[0], e, f, false);
    branches.switch(MAIN).unwrap();
    let preview = branches.preview_merge(fork, None).unwrap();
    assert_eq!(preview.conflicts().len(), 1);
    let conflict = &preview.conflicts()[0];
    let mut choice = preview.resolutions();
    preview.choose_edge(&mut choice, conflict, side).unwrap();
    let resolved = branches.preview_merge(fork, Some(&choice)).unwrap();
    assert!(
        resolved.conflicts().is_empty(),
        "{conflict:?} led to {:?}",
        resolved.conflicts()
    );
    assert!(resolved.landed().is_some());
    assert_eq!(conflict.kind(), ConflictKind::Naming);
    let holders = [root, a, b, c, d, e, f];
    let displayed = holders
        .iter()
        .position(|row| row.id() == conflict.entity())
        .unwrap();
    let mut observed = vec![u8::try_from(displayed).unwrap()];
    assert_eq!(conflict, &initial.conflicts()[0]);
    branches
        .merge_branch(fork, Some(&choice), Some(resolved.digest()), None)
        .unwrap();
    let inspect = |pin: &PinnedSnapshot<Lots>| {
        let rows = [a, b, c, d, e, f];
        let ResolvedName::Plural(all) = pin
            .resolve_name(parent, NameSelection::AllDescendants)
            .unwrap()
        else {
            panic!("expected live descendants");
        };
        let source = side == Side::Source;

        let names = [
            local[0],
            local[1],
            incoming[0],
            incoming[1],
            nested[0],
            nested[1],
        ];
        for (row, name) in rows.into_iter().zip(names) {
            let kept = local.contains(&name) != source;
            assert!(pin.exists(row).unwrap());
            assert_eq!(pin.verify_name(name.id().to_bytes()).is_ok(), kept);
            assert_eq!(
                pin.name_of(row.id()).unwrap(),
                (kept && row != c).then_some(name)
            );
        }
        assert_eq!(pin.name_of(root.id()).unwrap(), None);
        symbolic_holders(all, &rows)
    };
    let descendants = inspect(&s.pin().unwrap());
    let landed = s.pin().unwrap().commit();
    assert!(branches.preview_merge(fork, None).unwrap().up_to_date());
    branches.merge_branch(fork, None, None, None).unwrap();
    assert_eq!(s.pin().unwrap().commit(), landed);
    let editor = s.principal();
    home.checkpoint().unwrap();
    drop(s);
    drop(home);
    disk.crash();
    let home = open(&disk);
    let s = home.session(editor).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.commit(), landed);
    assert_eq!(inspect(&pin), descendants);
    observed.extend(descendants);
    observed
}

#[test]
fn reverting_a_nested_split_disputes_the_nearest_shared_parent() {
    let home = open(&RamDisk::new());
    let (s, outer, [_, p, sibling]) = setup(&home);
    let pair = split(&s, outer, p, sibling, false);
    let [a, b, c, d, e, f, x, y] = edit(&s, |w| {
        let mut row = || w.insert(Parcel { area: 1 });
        Ok([
            row()?,
            row()?,
            row()?,
            row()?,
            row()?,
            row()?,
            row()?,
            row()?,
        ])
    })
    .unwrap();
    let grandchild = edit(&s, |w| {
        let child =
            w.split_entity::<Names, _>(pair[0], Role::Side, &[(ordinal(1), a), (ordinal(2), b)])?
                [0];
        Ok(w.split_entity::<Names, _>(child, Role::Side, &[(ordinal(3), c), (ordinal(4), d)])?[0])
    })
    .unwrap();
    let original = s.pin().unwrap().commit();
    let branches = s.branches();
    let fork = branches.create("keep").unwrap();
    branches.revert_commit(original).unwrap();
    let unrelated = split(&s, pair[1], x, y, false);
    branches.switch(fork).unwrap();
    let leaves = split(&s, grandchild, e, f, false);
    branches.switch(MAIN).unwrap();
    let preview = branches.preview_merge(fork, None).unwrap();
    assert_eq!(preview.conflicts().len(), 1);
    let conflict = &preview.conflicts()[0];
    assert_eq!(conflict.entity(), p.id());
    let mut choice = preview.resolutions();
    preview
        .choose_edge(&mut choice, conflict, Side::Source)
        .unwrap();
    branches
        .merge_branch(fork, Some(&choice), None, None)
        .unwrap();
    let pin = s.pin().unwrap();
    for (holder, name) in [
        (x, unrelated[0]),
        (y, unrelated[1]),
        (e, leaves[0]),
        (f, leaves[1]),
    ] {
        assert_eq!(pin.name_of(holder.id()).unwrap(), Some(name));
    }
}
