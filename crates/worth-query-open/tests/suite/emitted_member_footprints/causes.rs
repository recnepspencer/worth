use super::*;
use worth_query_ops::PinnedSnapshotOpsExt;
#[test]
fn causal_emitted_fields_follow_their_writer_across_reopen_and_disclosure() {
    use crate::suite::fixture::entrant;
    use worth_query_ops::CausalBudget;
    let budget = CausalBudget {
        max_nodes: 32,
        max_depth: 5,
    };
    let world = |hidden: bool| {
        let disk = RamDisk::new();
        let w = setup(&disk, &[if hidden { "a:5=a" } else { "" }, "b:6=b"]);
        let id = w.members[0];
        let denied = w
            .home
            .session(entrant(&w.home, "supplier"))
            .unwrap()
            .pin()
            .unwrap();
        let answer = denied.impact(id, Member::PLAN, budget).unwrap();
        assert!(answer.derived.is_empty() && !answer.truncated);
        if hidden {
            let stud = w.stud("a");
            assert!(denied
                .why_derived(stud, Stud::LENGTH, budget)
                .unwrap()
                .is_none());
            let inspect = |s: &Session<Framing>| {
                let pin = s.pin().unwrap();
                let forward = pin.impact(id, Member::PLAN, budget).unwrap();
                let back = pin.why_derived(stud, Stud::LENGTH, budget).unwrap();
                assert!(
                    forward.derived.contains(&(stud.id(), Stud::LENGTH.id())) && back.is_some(),
                    "{forward:?} {back:?}"
                );
                assert!(forward.derived.iter().all(|c| c.0 == stud.id()));
                let tree = back.unwrap();
                assert!(tree
                    .edges
                    .contains(&(tree.root, (id.id(), Member::PLAN.id()))));
                assert!(tree
                    .commits
                    .contains(&((id.id(), Member::PLAN.id()), pin.commit())));
                (forward, tree)
            };
            let before = inspect(&w.s);
            let who = w.s.principal();
            drop((denied, w.s));
            w.home.close().unwrap();
            drop(w.home);
            let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let count = calls.clone();
            let home = builder(&disk)
                .bind_row_producer::<Layout>(move |r, id, rows| {
                    count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    layout(r, id, rows)
                })
                .bind_producer::<Trace>(|_, _| Ok(0))
                .open()
                .unwrap()
                .0;
            assert_eq!(before, inspect(&home.session(who).unwrap()));
            assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 0);
        }
        answer
    };
    assert_eq!(world(false), world(true));
}

#[test]
fn causal_emissions_continue_through_a_hosted_stud() {
    let w = setup(&RamDisk::new(), &["a:5=a", "b:6=b", "c:7=c"]);
    let first = w.stud("a");
    let second = w.stud("b");
    let distant = w.stud("c");
    w.edit(&[(1, Edit::Host(Some(first)))]).unwrap();
    let pin = w.s.pin().unwrap();
    let budget = worth_query_ops::CausalBudget {
        max_nodes: 32,
        max_depth: 5,
    };
    let forward = pin.impact(w.members[0], Member::PLAN, budget).unwrap();
    assert!(forward.derived.contains(&(second.id(), Stud::LENGTH.id())));
    assert!(!forward.derived.iter().any(|(id, _)| *id == distant.id()));
    let tree = pin
        .why_derived(second, Stud::LENGTH, budget)
        .unwrap()
        .unwrap();
    assert!(
        tree.edges.contains(&(
            (first.id(), Stud::LENGTH.id()),
            (w.members[0].id(), Member::PLAN.id())
        )),
        "{tree:?}"
    );
}
