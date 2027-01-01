//! A schedule is ordered by two kinds of plain precedence.
use super::fixture::{config, principal, OWNER};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::lowering::{TopologicalRank, WorthRelation};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthProducer,
    WorthReach,
};
use worth_query_host::{Acted, BranchId, Draft, Error, Home, InstalledAction, Run, Session, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

#[derive(WorthEntity)]
#[worth(name = "schedule.plan")]
pub struct Plan {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "schedule.task", disclosed_with = Plan)]
pub struct Task {
    pub plan: EntityRef<Plan>,
    #[worth(rank(group = Member, along(Before, Precedes)))]
    pub position: u64,
    pub effort: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "schedule.member", from = Task, to = Plan)]
pub struct Member;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "schedule.before", from = Task, to = Task)]
pub struct Before;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "schedule.private_before", from = Task, to = Task, identifiable)]
pub struct PrivateBefore {}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "schedule.private_member", from = Task, to = Plan, identifiable)]
pub struct PrivateMember {}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "schedule.precedes", from = Task, to = Task)]
pub struct Precedes;

#[derive(WorthReach)]
#[worth(name = "schedule.order", over = Task, along(Before, Precedes), rows = 16, edges = 32)]
pub struct ScheduleOrder;

#[worth_query_host::action(name = "schedule.seed", writes(Plan, Task, Member, Precedes))]
pub fn seed_schedule(w: &mut Draft<'_, Schedule, SeedSchedule>) -> Result<Tasks, Error> {
    let plan = w.insert(Plan { number: 1 })?;
    let mut insert = |position| {
        let id = w.insert(Task {
            plan,
            position,
            effort: 1,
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
}

#[worth_query_host::action(name = "schedule.relate_before", writes(Before))]
pub fn relate_before(
    w: &mut Draft<'_, Schedule, RelateBefore>,
    from: EntityRef<Task>,
    to: EntityRef<Task>,
) -> Result<(), Error> {
    w.relate::<Before>(from, to)
}

#[worth_query_host::action(name = "schedule.relate_precedes", writes(Precedes))]
pub fn relate_precedes(
    w: &mut Draft<'_, Schedule, RelatePrecedes>,
    from: EntityRef<Task>,
    to: EntityRef<Task>,
) -> Result<(), Error> {
    w.relate::<Precedes>(from, to)
}

#[worth_query_host::action(name = "schedule.set_pos_and_before", writes(Task, Before))]
pub fn set_pos_and_before(
    w: &mut Draft<'_, Schedule, SetPosAndBefore>,
    from: EntityRef<Task>,
    position: u64,
    to: EntityRef<Task>,
) -> Result<(), Error> {
    w.set(from, Task::POSITION, position)?;
    w.relate::<Before>(from, to)
}

#[worth_query_host::action(name = "schedule.set_pos_and_precedes", writes(Task, Precedes))]
pub fn set_pos_and_precedes(
    w: &mut Draft<'_, Schedule, SetPosAndPrecedes>,
    from: EntityRef<Task>,
    position: u64,
    to: EntityRef<Task>,
) -> Result<(), Error> {
    w.set(from, Task::POSITION, position)?;
    w.relate::<Precedes>(from, to)
}

#[worth_query_host::action(name = "schedule.set_position", writes(Task))]
pub fn set_position(
    w: &mut Draft<'_, Schedule, SetPosition>,
    task: EntityRef<Task>,
    position: u64,
) -> Result<(), Error> {
    w.set(task, Task::POSITION, position)
}

#[worth_query_host::action(name = "schedule.set_all_positions", writes(Task))]
pub fn set_all_positions(
    w: &mut Draft<'_, Schedule, SetAllPositions>,
    tasks: worth_query_decl::BoundedVec<EntityRef<Task>, 4096>,
    position: u64,
) -> Result<(), Error> {
    for id in tasks.as_slice().iter().cloned().rev() {
        w.set(id, Task::POSITION, position)?;
    }
    Ok(())
}

#[worth_query_host::action(name = "schedule.set_effort", writes(Task))]
pub fn set_effort(
    w: &mut Draft<'_, Schedule, SetEffort>,
    task: EntityRef<Task>,
    effort: u64,
) -> Result<(), Error> {
    w.set(task, Task::EFFORT, effort)
}

#[worth_query_host::action(name = "schedule.remove_task", writes(Task, Member, Precedes))]
pub fn remove_task(
    w: &mut Draft<'_, Schedule, RemoveTask>,
    base: EntityRef<Task>,
    plan: EntityRef<Plan>,
    task: EntityRef<Task>,
) -> Result<(), Error> {
    w.unrelate::<Precedes>(base, task)?;
    w.unrelate::<Member>(task, plan)?;
    w.delete(task)
}

#[worth_query_host::action(name = "schedule.add_tail_task", writes(Task, Member, Precedes))]
pub fn add_tail_task(
    w: &mut Draft<'_, Schedule, AddTailTask>,
    plan: EntityRef<Plan>,
    base: EntityRef<Task>,
    position: u64,
) -> Result<EntityRef<Task>, Error> {
    let e = w.insert(Task {
        plan,
        position,
        effort: 1,
    })?;
    w.relate::<Member>(e, plan)?;
    w.relate::<Precedes>(base, e)?;
    Ok(e)
}

#[derive(WorthProducer)]
#[worth(name = "schedule.slot", subject = Task, output = u64, rank = Task::POSITION, owner = Task::PLAN, footprint = global("any task may precede another"), reads(Task::POSITION), reaches(ScheduleOrder))]
pub struct Slot;

const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: worth_query_decl::Ability::Approve,
    distinct_from_authors: true,
};

#[worth_query_host::action(
    name = "schedule.sign",
    subject = owner,
    writes(Plan),
    branch_quorum = REVIEW
)]
pub fn sign(
    w: &mut Draft<'_, Schedule, Sign>,
    owner: EntityRef<Plan>,
    number: u64,
) -> Result<(), Error> {
    w.set(owner, Plan::NUMBER, number)
}

worth_program! {
    pub struct Schedule;
    name: "schedule.core",
    declare: [
        ScheduleOrder, Plan, Task, Slot,
        SeedSchedule, RelateBefore, RelatePrecedes, SetPosAndBefore, SetPosAndPrecedes,
        SetPosition, SetAllPositions, SetEffort, RemoveTask, AddTailTask, Sign,
        Member, Before, Precedes
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, calls: Arc<AtomicUsize>) -> Home<Schedule> {
    worth_query_open::HomeBuilder::<Schedule>::new(RamMedia::new(disk), config())
        .bind_producer::<Slot>(move |reads, id| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(reads.read_field(id, Task::POSITION)?)
        })
        .open()
        .unwrap()
        .0
}

type Tasks = [EntityRef<Task>; 5];

fn act<A>(s: &Session<Schedule>, input: A) -> Result<A::Output, Error>
where
    Schedule: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: InstalledAction<Schedule, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    s.act(Run::fresh(input))
        .and_then(Acted::executed)
        .map(|(result, _)| result)
}

fn seed(home: &Home<Schedule>) -> (Session<Schedule>, Tasks) {
    let s = home.session(principal(home, "planner", OWNER)).unwrap();
    let tasks = act(&s, SeedSchedule {}).unwrap();
    (s, tasks)
}

fn ranks(pin: &impl worth_query_host::ReadSource<Schedule>, tasks: Tasks) -> [u64; 5] {
    tasks.map(|id| {
        let rank = pin.as_view().row(id).unwrap().position;
        assert_eq!(pin.as_view().output::<Slot>(id).unwrap(), Some(rank));
        rank
    })
}

fn merge(s: &Session<Schedule>, side: BranchId, tasks: Tasks) -> [u64; 5] {
    let review = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(side))
        .unwrap();
    assert!(!review.fast_forward());
    assert!(review.conflicts().is_empty(), "{review:?}");
    assert!(review
        .conflicts()
        .iter()
        .all(|c| !matches!(c, worth_query_host::Conflict::Field { .. })));
    let preview = review.with_candidate(|pin| Ok(ranks(pin, tasks))).unwrap();
    s.branches()
        .merge_branch(side, Some(review.digest().unwrap()), None)
        .unwrap();
    assert_eq!(ranks(&s.pin().unwrap(), tasks), preview);
    preview
}

#[test]
fn topological_assembly_refuses_independently_disclosed_edges_and_owners() {
    use worth_query_decl::{ProgramDecl, WorthProgram};
    const EDGE: TopologicalRank = TopologicalRank::new(
        Task::POSITION,
        &Member::RELATION,
        &[
            Before::RELATION,
            Precedes::RELATION,
            PrivateBefore::RELATION,
        ],
    );
    const OWNER_LINK: TopologicalRank = TopologicalRank::new(
        Task::POSITION,
        &PrivateMember::RELATION,
        &[Before::RELATION, Precedes::RELATION],
    );
    let parts = worth_query_decl::lowering::ProgramParts {
        relations: &[
            Member::RELATION,
            Before::RELATION,
            Precedes::RELATION,
            PrivateBefore::RELATION,
            PrivateMember::RELATION,
        ],
        ..Schedule::PARTS
    };
    ProgramDecl::assemble(Schedule::NAME, 1, &parts).unwrap();
    let results = [
        worth_query_decl::lowering::ProgramParts {
            topological_ranks: &[EDGE],
            ..parts
        },
        worth_query_decl::lowering::ProgramParts {
            topological_ranks: &[OWNER_LINK],
            ..parts
        },
    ]
    .map(|p| ProgramDecl::assemble(Schedule::NAME, 1, &p).map(drop));
    assert!(results.iter().all(Result::is_err), "{results:?}");
}

#[test]
fn crossed_precedence_is_repaired_before_ranked_production() {
    let home = open(&RamDisk::new(), Arc::default());
    let (s, tasks @ [_, a, _, c, d]) = seed(&home);
    let side = s.branches().create("side").unwrap();
    s.branches().switch(side).unwrap();
    act(&s, RelateBefore { from: c, to: d }).unwrap();
    assert_eq!(ranks(&s.pin().unwrap(), tasks), [0, 10, 20, 30, 40]);
    s.branches().switch(MAIN).unwrap();
    act(
        &s,
        SetPosAndBefore {
            from: d,
            position: 5,
            to: a,
        },
    )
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
    act(&s, RelateBefore { from: d, to: c }).unwrap();
    assert_eq!(vector("sparse"), ranks(&s.pin().unwrap(), tasks));
    s.branches().switch(MAIN).unwrap();
    act(&s, RelatePrecedes { from: b, to: a }).unwrap();
    assert_eq!(ranks(&s.pin().unwrap(), tasks), [0, 20, 10, 30, 40]);
    assert_eq!(merge(&s, side, tasks), [0, 20, 10, 40, 30]);
}

#[test]
fn concurrent_repairs_of_the_same_position_merge_without_choices() {
    let home = open(&RamDisk::new(), Arc::default());
    let (s, tasks @ [_, a, b, _, d]) = seed(&home);
    let side = s.branches().create("side").unwrap();
    s.branches().switch(side).unwrap();
    act(&s, RelatePrecedes { from: d, to: a }).unwrap();
    assert_eq!(s.pin().unwrap().row(a).unwrap().position, 40);
    s.branches().switch(MAIN).unwrap();
    act(&s, RelatePrecedes { from: b, to: a }).unwrap();
    assert_eq!(s.pin().unwrap().row(a).unwrap().position, 20);
    let [_, ra, rb, _, rd] = merge(&s, side, tasks);
    assert!(rb < ra && rd < ra);
}

fn delete_task(s: &Session<Schedule>, base: EntityRef<Task>, a: EntityRef<Task>) {
    let plan = s.pin().unwrap().row(a).unwrap().plan;
    act(
        s,
        RemoveTask {
            base,
            plan,
            task: a,
        },
    )
    .unwrap();
}

#[test]
fn deleted_task_stays_deleted_when_an_unrelated_edge_displaces_it() {
    for delete_on_main in [true, false] {
        let home = open(&RamDisk::new(), Arc::default());
        let (s, [base, a, _, c, d]) = seed(&home);
        // Place a between c and d. Crossing d -> c moves a without
        // either adding or removing an edge incident to a.
        act(
            &s,
            SetPosition {
                task: a,
                position: 35,
            },
        )
        .unwrap();
        let side = s.branches().create("side").unwrap();
        let (repair, delete) = if delete_on_main {
            (side, MAIN)
        } else {
            (MAIN, side)
        };
        s.branches().switch(repair).unwrap();
        act(&s, RelatePrecedes { from: d, to: c }).unwrap();
        assert_eq!(s.pin().unwrap().row(a).unwrap().position, 30);
        s.branches().switch(delete).unwrap();
        delete_task(&s, base, a);
        s.branches().switch(MAIN).unwrap();
        let review = s
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(side))
            .unwrap();
        assert!(review.conflicts().is_empty(), "{review:?}");
        assert!(review
            .conflicts()
            .iter()
            .all(|c| !matches!(c, worth_query_host::Conflict::Field { .. })));
        s.branches()
            .merge_branch(side, Some(review.digest().unwrap()), None)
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
    act(&s, SetEffort { task: a, effort: 2 }).unwrap();
    s.branches().switch(MAIN).unwrap();
    delete_task(&s, base, a);
    let review = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(side))
        .unwrap();
    assert!(
        matches!(
            review.conflicts(),
            [worth_query_host::Conflict::Delete { .. }]
        ),
        "{:?}",
        review.conflicts()
    );
}

#[test]
fn cycle_across_kinds_and_branches_blocks_review_and_commit() {
    let home = open(&RamDisk::new(), Arc::default());
    let (s, [_, a, b, _, _]) = seed(&home);
    let side = s.branches().create("side").unwrap();
    s.branches().switch(side).unwrap();
    act(&s, RelateBefore { from: b, to: a }).unwrap();
    s.branches().switch(MAIN).unwrap();
    act(&s, RelatePrecedes { from: a, to: b }).unwrap();
    let head = s.pin().unwrap().commit();
    let review = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(side))
        .unwrap();
    assert!(
        matches!(
            review.conflicts(),
            [worth_query_host::Conflict::Policy { .. }]
        ),
        "{:?}",
        review.conflicts()
    );
    assert!(s.branches().merge_branch(side, None, None).is_err());
    let error = act(&s, RelatePrecedes { from: b, to: a }).unwrap_err();
    assert_eq!(error.spec().code, "REL_TOPOLOGICAL_RANK_CYCLE");
    assert_eq!(s.pin().unwrap().commit(), head);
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

mod rank_order;
