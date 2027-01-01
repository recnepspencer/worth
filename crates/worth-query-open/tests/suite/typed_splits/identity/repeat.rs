//! A losing split can change again after its first merge became a base.

use worth_query_host::{NameSelection, PinnedSnapshot, ResolvedName, Side, SnapshotRead, MAIN};
use worth_query_open::RamDisk;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

use super::super::{
    open, run, setup, split, InsertEight, InsertPair, Lots, NestedGrandchild, Role, SplitInsertPair,
};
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
    let (incoming, c, d) = s
        .act_ephemeral(SplitInsertPair {
            parent: parent.id(),
            role: Role::End as u16,
            left_area: 7,
            left_index: 8,
            right_area: 13,
            right_index: 9,
        })
        .unwrap();
    branches.switch(MAIN).unwrap();
    let initial = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    let mut plan = initial.clone_merge().unwrap();
    plan.resolve(&initial.conflicts()[0], Side::Target).unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(plan.clone_merge().unwrap(), None)
        .unwrap();
    assert_eq!(s.pin().unwrap().name_of(c.id()).unwrap(), None);
    branches.switch(fork).unwrap();
    let (e, f) = run(
        &s,
        InsertPair {
            scope: None,
            a: 2,
            b: 5,
        },
    )
    .unwrap();
    let nested = split(&s, incoming[0], e, f, false);
    branches.switch(MAIN).unwrap();
    let preview = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert_eq!(preview.conflicts().len(), 1);
    let conflict = &preview.conflicts()[0];
    let mut choice = preview.clone_merge().unwrap();
    choice.resolve(conflict, side).unwrap();
    let resolved = {
        let mut _r = choice.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    assert!(
        resolved.conflicts().is_empty(),
        "{conflict:?} led to {:?}",
        resolved.conflicts()
    );
    assert!(resolved.with_candidate(|_| Ok(())).is_ok());
    assert!(matches!(conflict, worth_query_host::Conflict::Name { .. }));
    let holders = [root, a, b, c, d, e, f];
    let displayed = holders
        .iter()
        .position(|row| row.id() == conflict.entity())
        .unwrap();
    let mut observed = vec![u8::try_from(displayed).unwrap()];
    assert_eq!(conflict, &initial.conflicts()[0]);
    branches
        .ref_transaction()
        .unwrap()
        .land(choice.clone_merge().unwrap(), None)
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
    assert!(branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap()
        .up_to_date());
    branches.merge_branch(fork, None, None).unwrap();
    assert_eq!(s.pin().unwrap().commit(), landed);
    let editor = s.principal();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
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
    let [a, b, c, d, e, f, x, y] = s.act_ephemeral(InsertEight { area: 1 }).unwrap();
    let grandchild = s
        .act_ephemeral(NestedGrandchild {
            parent: pair[0].id(),
            a,
            b,
            c,
            d_row: d,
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
    let preview = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert_eq!(preview.conflicts().len(), 1);
    let conflict = &preview.conflicts()[0];
    assert_eq!(conflict.entity(), p.id());
    let mut choice = preview.clone_merge().unwrap();
    choice.resolve(conflict, Side::Source).unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(choice.clone_merge().unwrap(), None)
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
