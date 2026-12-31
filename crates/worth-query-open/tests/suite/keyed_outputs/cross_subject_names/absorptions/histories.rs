//! What a kept name absorbed is part of history. It is undone, redone and
//! recovered with the commit, and lands beside what main did meanwhile.
use super::*;

const START: [&str; 3] = ["right=r", "l=l", "k=k"];

#[test]
fn an_absorption_is_undone_redone_and_recovered_with_its_commit() {
    for (shelf, key) in KEPT {
        let disk = RamDisk::new();
        let w = setup(&disk, &START);
        let names = [w.name(0, "right"), w.name(1, "l"), w.name(2, "k")];
        let right = w.parcel(0, "right");
        let at = |s: &Session<Storage>| names.map(|name| resolved(s, name).unwrap());
        let apart = [["0/right"], ["1/l"], ["2/k"]];
        let end = format!("{shelf}/{key}");
        let first = format!("{key}<<right+l");
        let mut plans = [(0, ""), (2, "k=k")];
        let both = format!("{first} k=k");
        plans[shelf / 2].1 = [&*first, &*both][shelf / 2];

        let before = w.s.pin().unwrap().commit();
        let mut ops: Vec<_> = plans
            .into_iter()
            .map(|(shelf, plan)| ArrangeOp::SetShelfParcels {
                shelf: w.shelves[shelf],
                parcels: text(plan),
            })
            .collect();
        ops.push(ArrangeOp::DeleteShelf {
            shelf: w.shelves[1],
        });
        ops.push(ArrangeOp::AbortWithNotFound {
            id: w.shelves[1].id(),
        });
        let abandoned = w.s.act(Run::fresh(Arrange {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        }));
        assert!(abandoned.is_err());
        assert_eq!(w.s.pin().unwrap().commit(), before);
        assert_eq!(at(&w.s), apart);

        w.change(&[1], &plans).unwrap();
        let once = [[&*end], [&*end], ["2/k"]];
        assert_eq!(at(&w.s), once);
        // The kept parcel absorbs again, now where it stands.
        let again = format!("{key}<<{key}+k");
        let mut plans = [(0, ""), (2, "")];
        plans[shelf / 2].1 = &again;
        w.plan(&plans).unwrap();
        let twice = [[&*end]; 3];
        assert_eq!(at(&w.s), twice);

        w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
        assert_eq!(at(&w.s), once);
        w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
        assert_eq!(at(&w.s), apart);
        assert_eq!(w.parcel(0, "right"), right);
        w.s.history().redo(&w.s.branch_head().unwrap()).unwrap();
        assert_eq!(at(&w.s), once);
        w.s.history().redo(&w.s.branch_head().unwrap()).unwrap();
        assert_eq!(at(&w.s), twice);
        assert_eq!(w.name(shelf as u64, key), names[0]);

        let who = w.s.principal();
        drop(w);
        disk.crash();
        let (home, _) = open_storage(&disk);
        let s = home.session(who).unwrap();
        assert_eq!(at(&s), twice);
        s.history().undo(&s.branch_head().unwrap()).unwrap();
        s.history().undo(&s.branch_head().unwrap()).unwrap();
        assert_eq!(at(&s), apart);
        assert!(named(&s.pin().unwrap()).values().all(|n| names.contains(n)));
    }
}

/// A draft absorbs what main dropped meanwhile.
#[test]
fn a_parcel_main_dropped_still_lands_in_the_name_that_absorbed_it() {
    for (shelf, key) in KEPT {
        let w = setup(&RamDisk::new(), &START);
        let [right, l] = [w.name(0, "right"), w.name(1, "l")];
        let draft = w.fork();
        let (gone, plans) = absorbing((shelf, key), 1, false);
        let plans = borrowed(&plans, &gone);
        w.plan(&plans).unwrap();
        w.s.branches().switch(MAIN).unwrap();
        w.plan(&[(1, "")]).unwrap();
        assert!(w.now(l).is_empty());
        w.land(draft);
        let end = format!("{shelf}/{key}");
        assert_eq!([w.now(right), w.now(l)], [[&*end], [&*end]]);
    }
}

/// Main split the parcel a draft absorbed, or moved the one it kept.
#[test]
fn a_draft_never_absorbs_over_what_main_made_of_either_parcel() {
    let split: Plans<'_> = &[(1, ""), (2, "k=k a<l#1 b<l#2")];
    let moved: Plans<'_> = &[(0, ""), (2, "n<<right+k")];
    for (drafted, main) in [
        (&[(0, "right<<right+l"), (1, "")][..], split),
        (&[(0, "m<<right+l"), (1, "")][..], split),
        (&[(0, ""), (1, "m<<right+l")][..], moved),
        (&[(0, ""), (1, "l<<l+right")][..], moved),
    ] {
        let w = setup(&RamDisk::new(), &START);
        let draft = w.fork();
        w.plan(drafted).unwrap();
        w.s.branches().switch(MAIN).unwrap();
        let before = w.names();
        w.plan(main).unwrap();
        let held = w.names();
        let ends = |w: &World| before.values().map(|&n| w.now(n)).collect::<Vec<_>>();
        let lineage = ends(&w);
        let preview =
            w.s.branches()
                .review(worth_query_host::ReviewTarget::Merge(draft))
                .map(drop);
        let merged = w.s.branches().merge_branch(draft, None, None);
        for refused in [preview, merged.map(drop)] {
            assert_eq!(refusal(refused), "divergent emitted lineage");
        }
        assert_eq!(w.names(), held);
        assert_eq!(ends(&w), lineage);
    }
}

/// A standing plan names `l`. The draft drops another shelf's `l` after it,
/// which the settled merge has nothing to do with.
#[test]
fn a_merge_that_settled_before_a_draft_absorbs_nothing_the_draft_drops() {
    for merged in [false, true] {
        let w = setup(&RamDisk::new(), &["right=r l=l", "l=other"]);
        w.plan(&[(0, "right<<right+l")]).unwrap();
        let [right, other] = [w.name(0, "right"), w.name(1, "l")];
        let steps = [(0, "right<<right+l p=p"), (1, "")];
        if merged {
            let draft = w.fork();
            for step in steps {
                w.plan(&[step]).unwrap();
            }
            w.s.branches().switch(MAIN).unwrap();
            w.diverge();
            w.land(draft);
        } else {
            let gesture = w.s.begin_gesture().unwrap();
            for step in steps {
                w.redraft(&gesture, &[], &[step]).unwrap();
            }
            gesture.adopt(None).unwrap();
        }
        assert_eq!(w.now(right), ["0/right"]);
        assert!(w.now(other).is_empty());
    }
}
