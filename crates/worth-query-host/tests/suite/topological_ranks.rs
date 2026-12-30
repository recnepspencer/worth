//! A schedule is ordered by both plain and identified precedences.
use super::fixture::{config, principal, OWNER};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, TopologicalRank, WorthAction,
    WorthProducer, WorthReach, WorthRelation, WorthSchema,
};
use worth_query_host::{
    Acted, BranchId, ConflictKind, Draft, Error, Home, RamDisk, RamMedia, Run, Session,
    SnapshotRead, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "schedule.plan")]
pub struct Plan {
    pub number: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "schedule.task", disclosed_with = Plan)]
pub struct Task {
    pub plan: EntityRef<Plan>,
    pub position: u64,
    pub effort: u64,
    #[worth(weak_ref = "the previous task may have been deleted")]
    pub previous: Option<EntityRef<Task>>,
}

#[derive(WorthSchema)]
#[worth(relation = "schedule.member", from = Task, to = Plan)]
pub struct Member;

#[derive(WorthSchema)]
#[worth(relation = "schedule.before", from = Task, to = Task, identifiable)]
pub struct Before {
    pub weight: u64,
}

#[derive(WorthSchema)]
#[worth(relation = "schedule.precedes", from = Task, to = Task)]
pub struct Precedes;

#[derive(WorthReach)]
#[worth(reach = "schedule.order", over = Task, along(Before, Precedes), rows = 16, edges = 32)]
pub struct ScheduleOrder;

#[derive(WorthAction)]
#[worth(action = "schedule.edit", writes(Plan, Task, Member, Before, Precedes))]
pub struct Edit {}

#[derive(WorthProducer)]
#[worth(producer = "schedule.slot", subject = Task, output = u64, rank = Task::POSITION, owner = Task::PLAN, footprint = global("any task may precede another"), reads(Task::{POSITION, PREVIOUS}), reaches(ScheduleOrder))]
pub struct Slot;

const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: worth_query_host::Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(action = "schedule.sign", writes(Plan), branch_quorum = REVIEW)]
pub struct Sign {}

worth_program! {
    pub struct Schedule;
    name: "schedule.core",
    entities: [Plan, Task],
    relations: [Member, Before, Precedes],
    topological_ranks: [TopologicalRank::new(Task::POSITION, &Member::RELATION,
        &[Before::RELATION, Precedes::RELATION])],
    reaches: [ScheduleOrder],
    producers: [Slot],
    actions: [Edit, Sign],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, calls: Arc<AtomicUsize>) -> Home<Schedule> {
    Home::<Schedule>::builder(RamMedia::new(disk), config())
        .produce::<Slot>(move |reads, id| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(reads.field(id, Task::POSITION)?)
        })
        .open()
        .unwrap()
        .0
}

type Tasks = [EntityRef<Task>; 5];

fn edit<R>(
    s: &Session<Schedule>,
    f: impl Fn(&mut Draft<'_, Schedule, Edit>) -> Result<R, Error>,
) -> Result<R, Error> {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .map(|(result, _)| result)
}

fn seed(home: &Home<Schedule>) -> (Session<Schedule>, Tasks) {
    let s = home.session(principal(home, "planner", OWNER)).unwrap();
    let tasks = edit(&s, |w| {
        let plan = w.insert(Plan { number: 1 })?;
        let mut insert = |position| {
            let id = w.insert(Task {
                plan,
                position,
                effort: 1,
                previous: None,
            })?;
            w.relate::<Member>(id, plan)?;
            Ok::<_, Error>(id)
        };
        let tasks = [
            insert(0)?,
            insert(10)?,
            insert(20)?,
            insert(30)?,
            insert(40)?,
        ];
        for &id in &tasks[1..] {
            w.relate::<Precedes>(tasks[0], id)?;
        }
        Ok(tasks)
    })
    .unwrap();
    (s, tasks)
}

fn ranks(pin: &impl SnapshotRead<Schedule>, tasks: Tasks) -> [u64; 5] {
    tasks.map(|id| {
        let rank = pin.row(id).unwrap().position;
        assert_eq!(pin.produced::<Slot>(id).unwrap(), Some(rank));
        rank
    })
}

fn merge(s: &Session<Schedule>, side: BranchId, tasks: Tasks) -> [u64; 5] {
    let review = s.branches().review(side).unwrap();
    assert!(!review.fast_forward());
    assert!(review.conflicts().is_empty(), "{review:?}");
    assert!(review.field_conflicts().is_empty());
    let preview = review.with_candidate(|pin| Ok(ranks(pin, tasks))).unwrap();
    s.branches()
        .merge_branch(side, Some(review.digest()), None)
        .unwrap();
    assert_eq!(ranks(&s.pin().unwrap(), tasks), preview);
    preview
}

#[test]
fn required_reach_refuses_identifiable_hops_even_when_the_producer_catches_the_error() {
    for catch in [false, true] {
        let home = Home::<Schedule>::builder(RamMedia::new(&RamDisk::new()), config())
            .produce::<Slot>(move |reads, id| {
                let Some(previous) = reads.field(id, Task::PREVIOUS)? else {
                    return Ok(reads.field(id, Task::POSITION)?);
                };
                let answer = reads.reaches::<ScheduleOrder>(previous, id);
                if catch {
                    return Ok(u64::from(answer.unwrap_or(false)));
                }
                assert!(answer.is_err());
                Ok(u64::from(answer?))
            })
            .open()
            .unwrap()
            .0;
        let (s, [_, _, _, c, d]) = seed(&home);
        edit(&s, |w| {
            w.relate_identified(c, d, Before { weight: 1 })?;
            assert!(w.reaches::<ScheduleOrder>(c, d)?);
            Ok(())
        })
        .unwrap();
        assert!(s.pin().unwrap().reaches::<ScheduleOrder>(c, d).unwrap());
        // The whole union must be admitted even for a reflexive query.
        for previous in [c, d] {
            let attempt = edit(&s, |w| w.set(d, Task::PREVIOUS, Some(previous)));
            assert!(
                matches!(
                    &attempt,
                    Err(Error::ProducerDefect {
                        defect: worth_query_host::ProducerDefect::Undeclared,
                        ..
                    })
                ),
                "{attempt:?}"
            );
        }
        let pin = s.pin().unwrap();
        assert_eq!(pin.row(d).unwrap().previous, None);
        assert_eq!(pin.produced::<Slot>(d).unwrap(), Some(40));
    }
}

#[test]
fn crossed_identified_precedence_is_repaired_before_ranked_production() {
    let home = open(&RamDisk::new(), Arc::default());
    let (s, tasks @ [_, a, _, c, d]) = seed(&home);
    let side = s.branches().create("side").unwrap();
    s.branches().switch(side).unwrap();
    edit(&s, |w| w.relate_identified(c, d, Before { weight: 1 })).unwrap();
    assert_eq!(ranks(&s.pin().unwrap(), tasks), [0, 10, 20, 30, 40]);
    s.branches().switch(MAIN).unwrap();
    edit(&s, |w| {
        w.set(d, Task::POSITION, 5)?;
        w.relate_identified(d, a, Before { weight: 2 })
    })
    .unwrap();
    assert_eq!(ranks(&s.pin().unwrap(), tasks), [0, 10, 20, 30, 5]);
    let result @ [_, ra, rb, rc, rd] = merge(&s, side, tasks);
    assert_eq!(vector("crossed"), result);
    assert!(rb < rc && rc < rd && rd < ra);
    assert!(s.pin().unwrap().reaches::<ScheduleOrder>(c, a).unwrap());
}

#[test]
fn disjoint_constraints_reuse_sparse_positions_and_merge_without_choices() {
    let home = open(&RamDisk::new(), Arc::default());
    let (s, tasks @ [_, a, b, c, d]) = seed(&home);
    let side = s.branches().create("side").unwrap();
    s.branches().switch(side).unwrap();
    edit(&s, |w| w.relate_identified(d, c, Before { weight: 1 })).unwrap();
    assert_eq!(vector("sparse"), ranks(&s.pin().unwrap(), tasks));
    s.branches().switch(MAIN).unwrap();
    edit(&s, |w| w.relate::<Precedes>(b, a)).unwrap();
    assert_eq!(ranks(&s.pin().unwrap(), tasks), [0, 20, 10, 30, 40]);
    assert_eq!(merge(&s, side, tasks), [0, 20, 10, 40, 30]);
}

#[test]
fn concurrent_repairs_of_the_same_position_merge_without_choices() {
    let home = open(&RamDisk::new(), Arc::default());
    let (s, tasks @ [_, a, b, _, d]) = seed(&home);
    let side = s.branches().create("side").unwrap();
    s.branches().switch(side).unwrap();
    edit(&s, |w| w.relate::<Precedes>(d, a)).unwrap();
    assert_eq!(s.pin().unwrap().row(a).unwrap().position, 40);
    s.branches().switch(MAIN).unwrap();
    edit(&s, |w| w.relate::<Precedes>(b, a)).unwrap();
    assert_eq!(s.pin().unwrap().row(a).unwrap().position, 20);
    let [_, ra, rb, _, rd] = merge(&s, side, tasks);
    assert!(rb < ra && rd < ra);
}

fn delete_task(s: &Session<Schedule>, base: EntityRef<Task>, a: EntityRef<Task>) {
    let plan = s.pin().unwrap().row(a).unwrap().plan;
    edit(s, |w| {
        w.unrelate::<Precedes>(base, a)?;
        w.unrelate::<Member>(a, plan)?;
        w.delete(a)
    })
    .unwrap();
}

#[test]
fn deleted_task_stays_deleted_when_an_unrelated_edge_displaces_it() {
    for delete_on_main in [true, false] {
        let home = open(&RamDisk::new(), Arc::default());
        let (s, [base, a, _, c, d]) = seed(&home);
        // Place a between c and d. Crossing d -> c moves a without
        // either adding or removing an edge incident to a.
        edit(&s, |w| w.set(a, Task::POSITION, 35)).unwrap();
        let side = s.branches().create("side").unwrap();
        let (repair, delete) = if delete_on_main {
            (side, MAIN)
        } else {
            (MAIN, side)
        };
        s.branches().switch(repair).unwrap();
        edit(&s, |w| w.relate::<Precedes>(d, c)).unwrap();
        assert_eq!(s.pin().unwrap().row(a).unwrap().position, 30);
        s.branches().switch(delete).unwrap();
        delete_task(&s, base, a);
        s.branches().switch(MAIN).unwrap();
        let review = s.branches().review(side).unwrap();
        assert!(review.conflicts().is_empty(), "{review:?}");
        assert!(review.field_conflicts().is_empty());
        s.branches()
            .merge_branch(side, Some(review.digest()), None)
            .unwrap();
        let pin = s.pin().unwrap();
        assert!(pin.stamp(a).unwrap().is_none());
        assert!(pin.row(d).unwrap().position < pin.row(c).unwrap().position);
    }
}

#[test]
fn deleted_task_still_conflicts_with_an_authored_field_edit() {
    let home = open(&RamDisk::new(), Arc::default());
    let (s, [base, a, ..]) = seed(&home);
    let side = s.branches().create("side").unwrap();
    s.branches().switch(side).unwrap();
    edit(&s, |w| w.set(a, Task::EFFORT, 2)).unwrap();
    s.branches().switch(MAIN).unwrap();
    delete_task(&s, base, a);
    let review = s.branches().review(side).unwrap();
    assert_eq!(
        review
            .conflicts()
            .iter()
            .map(|c| c.kind())
            .collect::<Vec<_>>(),
        [ConflictKind::ModifyDelete]
    );
}

#[test]
fn cycle_across_kinds_and_branches_blocks_review_and_commit() {
    let home = open(&RamDisk::new(), Arc::default());
    let (s, [_, a, b, _, _]) = seed(&home);
    let side = s.branches().create("side").unwrap();
    s.branches().switch(side).unwrap();
    edit(&s, |w| w.relate_identified(b, a, Before { weight: 1 })).unwrap();
    s.branches().switch(MAIN).unwrap();
    edit(&s, |w| w.relate::<Precedes>(a, b)).unwrap();
    let head = s.pin().unwrap().commit();
    let review = s.branches().review(side).unwrap();
    assert_eq!(
        review
            .conflicts()
            .iter()
            .map(|c| c.kind())
            .collect::<Vec<_>>(),
        [ConflictKind::Law]
    );
    assert!(s.branches().merge_branch(side, None, None).is_err());
    let error = edit(&s, |w| w.relate::<Precedes>(b, a)).unwrap_err();
    assert_eq!(error.spec().code, "REL_TOPOLOGICAL_RANK_CYCLE");
    assert_eq!(s.pin().unwrap().commit(), head);
}

#[test]
fn fresh_disjoint_rank_preserves_existing_rows_and_reopens_without_settlement() {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open(&disk, calls.clone());
    let (s, tasks @ [base, ..]) = seed(&home);
    let plan = s.pin().unwrap().row(base).unwrap().plan;
    let stamps = tasks.map(|id| s.pin().unwrap().stamp(id).unwrap().unwrap());
    let e = edit(&s, |w| {
        let e = w.insert(Task {
            plan,
            position: u64::MAX,
            effort: 1,
            previous: None,
        })?;
        w.relate::<Member>(e, plan)?;
        w.relate::<Precedes>(base, e)?;
        Ok(e)
    })
    .unwrap();
    assert_eq!(
        tasks.map(|id| s.pin().unwrap().stamp(id).unwrap().unwrap()),
        stamps
    );
    assert_eq!(ranks(&s.pin().unwrap(), tasks), [0, 10, 20, 30, 40]);
    let who = s.principal();
    drop(s);
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    assert!(calls.swap(0, Ordering::Relaxed) > 0);
    let reopened = open(&disk, calls.clone());
    let session = reopened.session(who).unwrap();
    let pin = session.pin().unwrap();
    assert_eq!(ranks(&pin, tasks), [0, 10, 20, 30, 40]);
    assert_eq!(pin.produced::<Slot>(e).unwrap(), Some(u64::MAX));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

fn vector(name: &str) -> Vec<u64> {
    let model = include_str!("../../../../proofs/lean/relational/TopologicalRank.lean");
    let (_, tail) = model
        .split_once(&format!("def {name} : List Nat := ["))
        .unwrap();
    tail.split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|v| v.trim().parse().unwrap())
        .collect()
}

#[test]
fn equal_ranks_follow_entity_order_after_eligible_predecessors() {
    let home = open(&RamDisk::new(), Arc::default());
    let (s, mut tasks) = seed(&home);
    edit(&s, |w| {
        for id in tasks.into_iter().rev() {
            w.set(id, Task::POSITION, 7)?;
        }
        Ok(())
    })
    .unwrap();
    // Only the base is ready initially. All other rows then tie.
    tasks[1..].sort_by_key(|id| id.id());
    assert_eq!(vector("tied"), ranks(&s.pin().unwrap(), tasks));
}

#[test]
fn assembly_refuses_duplicate_ranks_unregistered_relations_and_wrong_endpoints() {
    use worth_query_decl::{ProgramDecl, WorthProgram};
    const RULE: TopologicalRank =
        TopologicalRank::new(Task::POSITION, &Member::RELATION, &[Before::RELATION]);
    const WRONG: TopologicalRank =
        TopologicalRank::new(Task::POSITION, &Member::RELATION, &[Member::RELATION]);
    const WRONG_OWNER: TopologicalRank =
        TopologicalRank::new(Task::POSITION, &Before::RELATION, &[Precedes::RELATION]);
    let parts = Schedule::PARTS;
    for invalid in [
        parts.topological_ranks(&[RULE, RULE]),
        parts.topological_ranks(&[WRONG]),
        parts.topological_ranks(&[WRONG_OWNER]),
        parts.relations(&[Member::RELATION, Before::RELATION]),
        parts.producers(&[]),
    ] {
        assert!(matches!(
            ProgramDecl::assemble(Schedule::NAME, 1, &invalid),
            Err(worth_query_decl::Error::InvalidDeclaration { .. })
        ));
    }
}

#[test]
fn signed_trial_and_publication_keep_the_reviewed_order() {
    use worth_query_host::{Ability, GrantTarget, SignedMergePreparation, SignedMergeStatus};
    let home = open(&RamDisk::new(), Arc::default());
    let (s, tasks @ [base, a, _, c, d]) = seed(&home);
    let owner = s.pin().unwrap().row(base).unwrap().plan;
    let side = s.branches().create("side").unwrap();
    s.branches().switch(side).unwrap();
    edit(&s, |w| w.relate_identified(c, d, Before { weight: 1 })).unwrap();
    s.branches().switch(MAIN).unwrap();
    edit(&s, |w| {
        w.set(d, Task::POSITION, 5)?;
        w.relate::<Precedes>(d, a)
    })
    .unwrap();
    let reviewer = principal(&home, "reviewer", &[OWNER, &[Ability::Approve]].concat());
    super::fixture::grant(
        &home,
        ("review side", reviewer),
        OWNER,
        GrantTarget::Branch(side),
    );
    let refs = s.branches().ref_transaction().unwrap();
    let review = refs.review(side).unwrap();
    let preview = review.with_candidate(|pin| Ok(ranks(pin, tasks))).unwrap();
    assert_eq!(vector("crossed"), preview);
    let plan = refs
        .plan_signed_merge(&review, [1; 32], owner.id(), Sign {}, |w, _| {
            w.set(owner, Plan::NUMBER, 2)
        })
        .unwrap();
    home.session(reviewer)
        .unwrap()
        .branches()
        .approve(plan.proposal())
        .unwrap();
    let (_, trial) = s
        .inspect_signed_merge(&plan, |_, pin| Ok(ranks(pin, tasks)))
        .unwrap();
    assert_eq!(trial, preview);
    let SignedMergePreparation::Staged(stage, prepared) = s
        .prepare_signed_merge(&plan, None, |pin| Ok(ranks(pin, tasks)))
        .unwrap()
    else {
        panic!("expected an approved merge")
    };
    assert_eq!(prepared, preview);
    assert!(matches!(
        s.publish_signed_merge(stage).unwrap(),
        SignedMergeStatus::Published(_)
    ));
    let pin = s.pin().unwrap();
    assert_eq!(ranks(&pin, tasks), preview);
    assert_eq!(pin.row(owner).unwrap().number, 2);
}
