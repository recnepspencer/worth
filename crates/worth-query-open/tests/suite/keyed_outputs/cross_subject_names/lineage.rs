//! Successors keep a parcel's lineage whichever shelves they land on.
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::{OpsCommittedExt, OpsReadExt};

#[test]
fn a_shelf_whose_plan_stays_is_neither_rerun_nor_rewritten_by_a_siblings_split() {
    let w = setup(&RamDisk::new(), &["w0=first", "", ""]);
    let whole = w.name(0, "w0");
    w.plan(&[(0, ""), (1, "left<w0#1"), (2, "right<w0#2")])
        .unwrap();
    assert_eq!(w.now(whole), ["1/left", "2/right"]);

    let right = w.parcel(2, "right");
    let before = w.s.pin().unwrap();
    w.runs.lock().unwrap().clear();
    let landed = w.plan(&[(0, "ll<left#1"), (1, "lr<left#2")]).unwrap();
    let runs = w.runs.lock().unwrap().clone();
    assert_eq!(runs.get(&w.shelves[2].id()), None, "{runs:?}");
    assert_eq!(landed.derived().evaluated, 2);
    let after = w.s.pin().unwrap();
    assert_eq!(after.stamp(right).unwrap(), before.stamp(right).unwrap());
    let moved = after.diff_from(&before).unwrap();
    let untouched = [right.id(), w.shelves[2].id()];
    assert!(moved.iter().all(|c| !untouched.contains(&c.entity)));
    assert_eq!(w.now(whole), ["0/ll", "1/lr", "2/right"]);
}

#[test]
fn a_merge_consumes_parcels_retired_by_a_deleted_shelf_and_by_a_live_one() {
    let disk = RamDisk::new();
    let w = setup(&disk, &["left=l", "middle=m", "right=r", ""]);
    let names = [w.name(0, "left"), w.name(1, "middle"), w.name(2, "right")];
    let at = |s: &Session<Storage>| names.map(|name| resolved(s, name).unwrap());
    let apart = [["0/left"], ["1/middle"], ["2/right"]];
    let merged = [["3/both"], ["3/both"], ["2/right"]];
    let right = w.parcel(2, "right");

    let before = w.s.pin().unwrap();
    let abandoned = w.s.act(Run::fresh(Arrange {
        ops: worth_query_decl::BoundedVec::new(vec![
            ArrangeOp::SetShelfParcels {
                shelf: w.shelves[3],
                parcels: text("both<left+middle"),
            },
            ArrangeOp::SetShelfParcels {
                shelf: w.shelves[1],
                parcels: text(""),
            },
            ArrangeOp::DeleteShelf {
                shelf: w.shelves[0],
            },
            ArrangeOp::AbortWithNotFound {
                id: w.shelves[0].id(),
            },
        ])
        .unwrap(),
    }));
    assert!(abandoned.is_err());
    assert_eq!(w.s.pin().unwrap().commit(), before.commit());
    assert_eq!(at(&w.s), apart);

    w.change(&[0], &[(1, ""), (3, "both<left+middle")]).unwrap();
    assert_eq!(at(&w.s), merged);
    let now = w.s.pin().unwrap();
    assert_eq!(now.stamp(right).unwrap(), before.stamp(right).unwrap());
    let lineage = now.lineage_of(w.parcel(3, "both")).unwrap().unwrap();
    assert_eq!(lineage.parents.len(), 2);

    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    assert_eq!(at(&w.s), apart);
    w.s.history().redo(&w.s.branch_head().unwrap()).unwrap();
    assert_eq!(at(&w.s), merged);
    worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
    let who = w.s.principal();
    drop((w, before, now));
    disk.crash();
    let (home, _) = open_storage(&disk);
    let s = home.session(who).unwrap();
    assert_eq!(at(&s), merged);
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(at(&s), apart);
}

#[test]
fn a_split_may_put_one_side_on_each_of_three_shelves() {
    let w = setup(&RamDisk::new(), &["w=first", "", ""]);
    let whole = w.name(0, "w");
    w.plan(&[(0, "a<w#1"), (1, "b<w#2"), (2, "c<w#3")]).unwrap();
    assert_eq!(w.now(whole), ["0/a", "1/b", "2/c"]);
    let now = w.s.pin().unwrap();
    for (index, shelf, key) in [(1, 0, "a"), (2, 1, "b"), (3, 2, "c")] {
        let side = now
            .resolve_side::<ParcelNames, _>(whole, Role::Side, &Side { index })
            .unwrap();
        assert_eq!(side, ResolvedName::Exact(w.parcel(shelf, key).id()));
    }
}

#[test]
fn a_parcel_split_onto_other_shelves_leaves_its_old_neighbours_named() {
    let w = setup(&RamDisk::new(), &["w=first keep=other", "", ""]);
    let (whole, kept) = (w.name(0, "w"), w.name(0, "keep"));
    let id = w.parcel(0, "keep");
    w.plan(&[(0, "keep=other"), (1, "a<w#1"), (2, "b<w#2")])
        .unwrap();
    assert_eq!(w.now(whole), ["1/a", "2/b"]);
    assert_eq!(w.now(kept), ["0/keep"]);
    assert_eq!(w.parcel(0, "keep"), id);
}

#[test]
fn equal_keys_on_two_shelves_follow_each_shelfs_own_parcel() {
    let w = setup(&RamDisk::new(), &["out=a", "out=b"]);
    let (a, b) = (w.name(0, "out"), w.name(1, "out"));
    assert_ne!(a, b);
    let halves = "x<out#1 y<out#2";
    w.plan(&[(0, halves), (1, halves)]).unwrap();
    assert_eq!(w.now(a), ["0/x", "0/y"]);
    assert_eq!(w.now(b), ["1/x", "1/y"]);
}

#[test]
fn a_birth_moves_to_another_shelf_in_the_commit_that_drops_it() {
    // Either shelf may settle first, and the old one may be taken down.
    for (from, to) in [(0, 1), (1, 0)] {
        for gone in [false, true] {
            let mut plans = ["", ""];
            plans[from] = "here=thing";
            let w = setup(&RamDisk::new(), &plans);
            let name = w.name(from as u64, "here");
            let there = (to, "there=thing");
            if gone {
                w.change(&[from], &[there]).unwrap();
            } else {
                w.plan(&[(from, ""), there]).unwrap();
            }
            assert_eq!(w.now(name), [format!("{to}/there")]);
            assert_eq!(w.name(to as u64, "there"), name);
        }
    }
}

#[test]
fn a_retired_birth_returns_on_another_shelf_with_its_old_parcel() {
    let w = setup(&RamDisk::new(), &["here=thing", ""]);
    let (name, id) = (w.name(0, "here"), w.parcel(0, "here"));
    w.plan(&[(0, "")]).unwrap();
    assert!(w.now(name).is_empty());
    w.plan(&[(1, "there=thing")]).unwrap();
    assert_eq!(w.name(1, "there"), name);
    assert_eq!(w.parcel(1, "there"), id);
}

#[test]
fn a_deleted_warehouse_hides_every_parcel_name_until_undo_returns_them() {
    let w = setup(&RamDisk::new(), &["w=first", "v=second"]);
    w.plan(&[(0, ""), (1, "v=second a<w#1 b<w#2")]).unwrap();
    let v = w.name(1, "v");
    let a = w.name(1, "a");
    let mut ops: Vec<_> = w
        .shelves
        .iter()
        .map(|&shelf| ArrangeOp::DeleteShelf { shelf })
        .collect();
    ops.push(ArrangeOp::DeleteWarehouse {
        warehouse: w.warehouse,
    });
    w.s.act(Run::fresh(Arrange {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    assert!(parcels(&w.s).is_empty());
    // No owner is left to disclose them.
    assert!([v, a].iter().all(|&name| resolved(&w.s, name).is_err()));
    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    assert_eq!(
        (w.now(v), w.now(a)),
        (vec!["1/v".into()], vec!["1/a".into()])
    );
}
