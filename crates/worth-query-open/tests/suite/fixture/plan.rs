//! A planning program whose rules read along relations: a task is done
//! only once every task it is blocked by is done, and a part is released
//! only while no open, risky change order affects it. A change order's
//! risk is sensitive, so a writer who may not read it is still refused by
//! the rule that does.

use std::sync::{Arc, Mutex};
use worth_query_decl::lowering::{Action, ChangedKey, Follow, Latest, WorthAction, WorthInvariant};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    Scope, ScopeRows, Violation, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Draft, Error, GrantTarget, Home, InstalledAction, Session, MAIN};

#[derive(Clone, Default)]
pub struct PlanRace {
    pub before_apply: Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>,
}

impl PlanRace {
    pub fn arm(&self, f: impl FnOnce() + Send + 'static) {
        *self.before_apply.lock().unwrap() = Some(Box::new(f));
    }

    pub fn fire_once(&self) {
        let f = self.before_apply.lock().unwrap().take();
        if let Some(f) = f {
            f();
        }
    }
}

use super::{config, grant, SCOPE};

#[derive(WorthEntity)]
#[worth(name = "plan.task")]
pub struct Task {
    pub title: BoundedString<32>,
    pub done: bool,
}

/// A task waits on the tasks it is blocked by.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.blocked_by", from = Task, to = Task)]
pub struct BlockedBy;

#[derive(WorthEntity)]
#[worth(name = "plan.note")]
pub struct Note {
    pub text: BoundedString<32>,
}

/// A note mentions tasks; no rule reads along it.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.mentions", from = Note, to = Task)]
pub struct Mentions;

#[derive(WorthEntity)]
#[worth(name = "plan.part")]
pub struct Part {
    pub released: bool,
}

#[derive(WorthEntity)]
#[worth(name = "plan.change_order")]
pub struct ChangeOrder {
    pub open: bool,
    #[worth(sensitive)]
    pub risk: i64,
}

/// A change order affects the parts it would change.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.affects", from = ChangeOrder, to = Part)]
pub struct Affects;

/// No done task has a blocker that is not done.
pub struct TaskIntegrity;

impl ::worth_query_decl::__macro::WorthDeclaration for TaskIntegrity {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for TaskIntegrity {
    const NAME: &'static str = "plan.task_integrity";
    type Entity = Task;
    const FOLLOWS: &'static [Follow<Task>] =
        &[worth_query_decl::FollowPath::targets::<BlockedBy>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Task>, tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
        for task in tasks.iter() {
            let blockers = task.reached(worth_query_decl::FollowPath::targets::<BlockedBy>())?;
            if task.get(Task::DONE)? && blockers.any(|b| Ok(!b.get(Task::DONE)?))? {
                return Err(Violation::new("a done task has an open blocker"));
            }
        }
        Ok(())
    }
}

/// No released part is affected by an open change order of risk 5 or more.
pub struct ReleaseGate;

pub const GATED: &str = "a released part is affected by an open risky change order";

impl ::worth_query_decl::__macro::WorthDeclaration for ReleaseGate {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for ReleaseGate {
    const NAME: &'static str = "plan.release_gate";
    type Entity = Part;
    const FOLLOWS: &'static [Follow<Part>] =
        &[worth_query_decl::FollowPath::sources::<Affects>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Part>) -> Scope<Part> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Part>, parts: ScopeRows<'_, Part>) -> Result<(), Violation> {
        for part in parts.iter() {
            let orders = part.reached(worth_query_decl::FollowPath::sources::<Affects>())?;
            let risky = |o: worth_query_decl::lowering::Row<'_, ChangeOrder>| {
                Ok(o.get(ChangeOrder::OPEN)? && o.get(ChangeOrder::RISK)? >= 5)
            };
            if part.get(Part::RELEASED)? && orders.any(risky)? {
                return Err(Violation::new(GATED));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "plan.op")]
#[repr(u8)]
pub enum PlanOp {
    InsertTask {
        title: BoundedString<32>,
        done: bool,
    } = 1,
    SetTaskDone {
        task: EntityRef<Task>,
        done: bool,
    } = 2,
    DeleteTask {
        task: EntityRef<Task>,
    } = 3,
    BlockTask {
        task: EntityRef<Task>,
        blocker: EntityRef<Task>,
    } = 4,
    UnblockTask {
        task: EntityRef<Task>,
        blocker: EntityRef<Task>,
    } = 5,
    BlockLastTasks = 6,
    InsertNote {
        text: BoundedString<32>,
    } = 7,
    MentionTask {
        note: EntityRef<Note>,
        task: EntityRef<Task>,
    } = 8,
    InsertPart {
        released: bool,
    } = 9,
    SetPartReleased {
        part: EntityRef<Part>,
        released: bool,
    } = 10,
    InsertChangeOrder {
        open: bool,
        risk: i64,
    } = 11,
    SetChangeOrderOpen {
        order: EntityRef<ChangeOrder>,
        open: bool,
    } = 12,
    SetChangeOrderRisk {
        order: EntityRef<ChangeOrder>,
        risk: i64,
    } = 13,
    DeleteChangeOrder {
        order: EntityRef<ChangeOrder>,
    } = 14,
    AffectPart {
        order: EntityRef<ChangeOrder>,
        part: EntityRef<Part>,
    } = 15,
    UnaffectPart {
        order: EntityRef<ChangeOrder>,
        part: EntityRef<Part>,
    } = 16,
    AffectLastOrderOnLastPart = 17,
    InsertTaskInScope {
        scope: u64,
        title: BoundedString<32>,
        done: bool,
    } = 18,
    MoveTaskScope {
        task: EntityRef<Task>,
        scope: u64,
    } = 19,
    SetTaskTitle {
        task: EntityRef<Task>,
        title: BoundedString<32>,
    } = 20,
}

#[derive(Clone, Debug, Default, WorthBinaryValue)]
#[worth(name = "plan.ops")]
pub struct PlanOps {
    pub ops: Vec<PlanOp>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.plan_result",version=1,life=owner)]
pub struct PlanResult {
    pub tasks: worth_query_decl::BoundedVec<EntityRef<Task>, 4096>,
    pub notes: worth_query_decl::BoundedVec<EntityRef<Note>, 4096>,
    pub parts: worth_query_decl::BoundedVec<EntityRef<Part>, 4096>,
    pub orders: worth_query_decl::BoundedVec<EntityRef<ChangeOrder>, 4096>,
}

#[worth_query_host::action(
    name = "plan.edit",
    writes(Task, BlockedBy, Note, Mentions, Part, ChangeOrder, Affects),
    with = PlanRace
)]
pub fn plan_edit(
    d: &mut Draft<'_, Plan, PlanEdit>,
    race: &PlanRace,
    batch: PlanOps,
) -> Result<PlanResult, Error> {
    race.fire_once();
    let mut out = PlanResult::default();
    for op in batch.ops {
        match op {
            PlanOp::InsertTask { title, done } => {
                out.tasks.try_push(d.insert(Task { title, done })?)?;
            }
            PlanOp::SetTaskDone { task, done } => d.set(task, Task::DONE, done)?,
            PlanOp::DeleteTask { task } => d.delete(task)?,
            PlanOp::BlockTask { task, blocker } => d.relate::<BlockedBy>(task, blocker)?,
            PlanOp::UnblockTask { task, blocker } => d.unrelate::<BlockedBy>(task, blocker)?,
            PlanOp::BlockLastTasks => {
                let n = out.tasks.len();
                d.relate::<BlockedBy>(out.tasks[n - 2], out.tasks[n - 1])?;
            }
            PlanOp::InsertNote { text } => out.notes.try_push(d.insert(Note { text })?)?,
            PlanOp::MentionTask { note, task } => d.relate::<Mentions>(note, task)?,
            PlanOp::InsertPart { released } => out.parts.try_push(d.insert(Part { released })?)?,
            PlanOp::SetPartReleased { part, released } => d.set(part, Part::RELEASED, released)?,
            PlanOp::InsertChangeOrder { open, risk } => {
                out.orders.try_push(d.insert(ChangeOrder { open, risk })?)?;
            }
            PlanOp::SetChangeOrderOpen { order, open } => d.set(order, ChangeOrder::OPEN, open)?,
            PlanOp::SetChangeOrderRisk { order, risk } => d.set(order, ChangeOrder::RISK, risk)?,
            PlanOp::DeleteChangeOrder { order } => d.delete(order)?,
            PlanOp::AffectPart { order, part } => d.relate::<Affects>(order, part)?,
            PlanOp::UnaffectPart { order, part } => d.unrelate::<Affects>(order, part)?,
            PlanOp::AffectLastOrderOnLastPart => {
                let o = *out.orders.last().expect("order");
                let p = *out.parts.last().expect("part");
                d.relate::<Affects>(o, p)?;
            }
            PlanOp::InsertTaskInScope { scope, title, done } => {
                out.tasks.try_push(
                    d.in_scope(worth_query_decl::ScopeKey::__from_raw_storage(scope))
                        .insert(Task { title, done })?,
                )?;
            }
            PlanOp::MoveTaskScope { task, scope } => {
                d.move_scope(task, worth_query_decl::ScopeKey::__from_raw_storage(scope))?;
            }
            PlanOp::SetTaskTitle { task, title } => {
                d.set(task, Task::TITLE, title)?;
            }
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Plan;
    name: "plan.core",
    version: 1,
    resources: [PlanRace],
    declare: [TaskIntegrity, ReleaseGate, Task, Note, Part, ChangeOrder, PlanEdit, BlockedBy, Mentions, Affects],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A fresh planning home.
pub fn plan_home() -> Home<Plan> {
    plan_home_with(PlanRace::default())
}

/// A fresh planning home with a custom concurrency hook.
pub fn plan_home_with(race: PlanRace) -> Home<Plan> {
    let media = worth_query_open::RamMedia::new(&worth_query_open::RamDisk::new());
    worth_query_open::HomeBuilder::<Plan>::new(media, config())
        .provide(race)
        .open()
        .unwrap()
        .0
}

/// A session of principal `name` holding `abilities` on the shared scope
/// and on `MAIN`.
pub fn planner(home: &Home<Plan>, name: &str, abilities: &[Ability]) -> Session<Plan> {
    let who: EntityId = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    grant(home, (name, who), abilities, GrantTarget::Scope(SCOPE));
    grant(
        home,
        (&format!("{name}@main"), who),
        abilities,
        GrantTarget::Branch(MAIN),
    );
    home.session(who).unwrap()
}

/// Runs a declared action on `Plan`.
pub fn edit<A>(session: &Session<Plan>, input: A) -> Result<A::Made, Error>
where
    Plan: worth_query_decl::lowering::Declares<Action, A>,
    A: InstalledAction<Plan, Refusal = Error> + WorthAction<Basis = Latest>,
{
    session.act(input).map_err(worth_query_host::Error::from)
}

/// Whether `outcome` is `rule` refusing with `message`.
pub fn refused_by<T: std::fmt::Debug>(outcome: Result<T, Error>, rule: &str, message: &str) {
    match outcome {
        Err(ref e) if e.invariant().is_some() => {
            let v = e.invariant().unwrap();
            assert_eq!((v.rule(), v.message()), (rule, message));
        }
        other => panic!("expected `{rule}` to refuse, got {other:?}"),
    }
}
