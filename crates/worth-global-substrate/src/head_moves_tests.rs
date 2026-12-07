use super::*;
use worth_foundational::facade::PartitionId;

type Heads = CrossBranchHeads<&'static str, u32, &'static str, u32>;

fn entity(slot: u64) -> EntityId {
    EntityId::new(PartitionId::main(), slot, 0)
}

fn reserve() -> impl FnMut(EntityId, &Option<u32>) -> Option<(&'static str, u32)> {
    |_, value| value.map(|units| ("pool", units))
}

fn total(heads: &Heads, plan: Option<&HeadMovePlan<&'static str, u32, &'static str, u32>>) -> u32 {
    let values = match plan {
        Some(plan) => heads.planned_contributions(plan, &"pool"),
        None => heads.contributions(&"pool"),
    };
    values.into_iter().map(|(_, units)| units).sum()
}

fn commit(heads: &mut Heads, branch: &'static str, head: u32, slot: u64, units: Option<u32>) {
    let plan = heads
        .plan_commit(&branch, Some(head), [(entity(slot), units)], reserve())
        .unwrap();
    heads.install(plan).unwrap();
}

fn rooted() -> Heads {
    let mut heads = Heads::default();
    let root = heads
        .plan(HeadMove::Root {
            branch: "main",
            head: 0,
        })
        .unwrap();
    heads.install(root).unwrap();
    for branch in ["b1", "b2"] {
        let fork = heads
            .plan(HeadMove::Fork {
                parent: "main",
                branch,
                head: 0,
            })
            .unwrap();
        heads.install(fork).unwrap();
    }
    heads
}

#[test]
fn undoing_a_release_exposes_the_reservation_it_would_restore() {
    let mut heads = rooted();
    commit(&mut heads, "b1", 10, 1, Some(60));
    commit(&mut heads, "b1", 11, 1, None);
    commit(&mut heads, "b2", 20, 2, Some(50));

    let undo = heads
        .plan(HeadMove::Select {
            branch: "b1",
            head: 10,
        })
        .unwrap();
    assert_eq!(total(&heads, None), 50);
    assert_eq!(total(&heads, Some(&undo)), 110);
    heads.abandon(undo);
    assert_eq!(heads.selection(&"b1").unwrap().get(entity(1)), None);
}

#[test]
fn an_unsettled_plan_refuses_a_competing_move_until_it_settles() {
    let mut heads = rooted();
    let first = heads
        .plan_commit(&"b1", Some(10), [(entity(1), Some(60))], reserve())
        .unwrap();
    assert!(matches!(
        heads.plan_commit(&"b2", Some(20), [(entity(2), Some(50))], reserve()),
        Err(HeadMoveDenial::EpochConflict)
    ));
    heads.install(first).unwrap();
    let second = heads
        .plan_commit(&"b2", Some(20), [(entity(2), Some(50))], reserve())
        .unwrap();
    assert_eq!(total(&heads, Some(&second)), 110);
    heads.abandon(second);
}

#[test]
fn retiring_the_last_referencing_branch_reports_reclamation() {
    let mut heads = rooted();
    commit(&mut heads, "b1", 10, 1, Some(5));
    let shared = heads
        .plan(HeadMove::Fork {
            parent: "b1",
            branch: "b3",
            head: 10,
        })
        .unwrap();
    assert_eq!(shared.reachability()[0].after, 2);
    heads.install(shared).unwrap();

    let first = heads.plan(HeadMove::Retire { branch: "b1" }).unwrap();
    assert!(first
        .reachability()
        .iter()
        .all(|change| !change.is_reclaimable()));
    heads.install(first).unwrap();
    let last = heads.plan(HeadMove::Retire { branch: "b3" }).unwrap();
    assert!(last.reachability()[0].is_reclaimable());
    heads.install(last).unwrap();
    assert!(heads
        .reachability()
        .agrees_with_rebuild(&heads.recount().unwrap()));
}

#[test]
fn an_unknown_fate_requires_a_rebuild_that_matches_installed_counts() {
    let mut heads = rooted();
    commit(&mut heads, "b1", 10, 1, Some(5));
    let plan = heads.plan(HeadMove::Retire { branch: "b2" }).unwrap();
    drop(plan);
    heads.poison();
    assert!(matches!(
        heads.plan(HeadMove::Retire { branch: "b2" }),
        Err(HeadMoveDenial::RebuildRequired)
    ));

    let b1 = heads.selection(&"b1").unwrap().fork();
    let rebuilt = Heads::rebuild([("b1", 10, b1)]).unwrap();
    assert_eq!(rebuilt.reachability().referenced_by(&"pool"), 1);
    assert_eq!(rebuilt.contributions(&"pool"), vec![("b1", 5)]);
}

#[test]
fn selecting_an_unretained_head_is_refused() {
    let mut heads = rooted();
    heads.release_heads(&[1]);
    assert!(matches!(
        heads.plan(HeadMove::Select {
            branch: "b2",
            head: 1
        }),
        Err(HeadMoveDenial::HeadNotRetained)
    ));
}

#[test]
fn a_shared_branch_stays_active_until_its_last_holder_retires() {
    let mut heads = rooted();
    commit(&mut heads, "b1", 10, 1, Some(5));
    let share = heads
        .plan(HeadMove::Fork {
            parent: "b1",
            branch: "b1",
            head: 10,
        })
        .unwrap();
    assert!(share.reachability().is_empty());
    heads.install(share).unwrap();

    let first = heads.plan(HeadMove::Retire { branch: "b1" }).unwrap();
    assert!(first.reachability().is_empty());
    heads.install(first).unwrap();
    assert_eq!(heads.contributions(&"pool"), vec![("b1", 5)]);

    let last = heads.plan(HeadMove::Retire { branch: "b1" }).unwrap();
    assert!(last.reachability()[0].is_reclaimable());
    heads.install(last).unwrap();
}

#[test]
fn a_fork_at_an_earlier_head_inherits_that_head_not_the_parents_current_one() {
    let mut heads = rooted();
    commit(&mut heads, "b1", 10, 1, Some(5));
    commit(&mut heads, "b1", 11, 1, None);
    let fork = heads
        .plan(HeadMove::Fork {
            parent: "b1",
            branch: "b3",
            head: 10,
        })
        .unwrap();
    assert_eq!(
        total(&heads, Some(&fork)),
        5,
        "the forked commit enabled the grant"
    );
    heads.install(fork).unwrap();
    assert_eq!(heads.contributions(&"pool"), vec![("b3", 5)]);
    assert!(matches!(
        heads.plan(HeadMove::Fork {
            parent: "b1",
            branch: "b4",
            head: 99,
        }),
        Err(HeadMoveDenial::HeadNotRetained)
    ));
}

#[test]
fn holding_a_shared_branch_keeps_its_planned_contributions() {
    let mut heads = rooted();
    commit(&mut heads, "b1", 10, 1, Some(5));
    let share = heads
        .plan(HeadMove::Fork {
            parent: "b1",
            branch: "b1",
            head: 10,
        })
        .unwrap();
    assert_eq!(
        heads.planned_contributions(&share, &"pool"),
        vec![("b1", 5)]
    );
    heads.abandon(share);
}

#[test]
fn a_child_forked_from_a_retired_parent_installs_from_the_retained_head() {
    let mut heads = rooted();
    commit(&mut heads, "b1", 10, 1, Some(40));
    let retire = heads.plan(HeadMove::Retire { branch: "b1" }).unwrap();
    heads.install(retire).unwrap();
    assert_eq!(total(&heads, None), 0);

    let fork = heads
        .plan(HeadMove::Fork {
            parent: "b1",
            branch: "c",
            head: 10,
        })
        .expect("a recovered child does not need its parent to be live");
    assert_eq!(total(&heads, Some(&fork)), 40);
    heads.install(fork).unwrap();
    assert_eq!(total(&heads, None), 40);
}
