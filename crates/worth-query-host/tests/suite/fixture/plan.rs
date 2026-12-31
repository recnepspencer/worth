//! A planning program whose rules read along relations: a task is done
//! only once every task it is blocked by is done, and a part is released
//! only while no open, risky change order affects it. A change order's
//! risk is sensitive, so a writer who may not read it is still refused by
//! the rule that does.

use worth_query_decl::lowering::{ChangedKey, Follow, WorthInvariant};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, RebacPolicy, Scope,
    ScopeRows, Violation, WorthAction, WorthEntity,
};
use worth_query_host::{Acted, Error, GrantTarget, Home, Run, Session, MAIN};

use super::{config, grant, text, SCOPE};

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
        &[worth_query_decl::lowering::FollowPath::targets::<BlockedBy>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Task>, tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
        for task in tasks.iter() {
            let blockers =
                task.reached(worth_query_decl::lowering::FollowPath::targets::<BlockedBy>())?;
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
        &[worth_query_decl::lowering::FollowPath::sources::<Affects>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Part>) -> Scope<Part> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Part>, parts: ScopeRows<'_, Part>) -> Result<(), Violation> {
        for part in parts.iter() {
            let orders =
                part.reached(worth_query_decl::lowering::FollowPath::sources::<Affects>())?;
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

#[derive(WorthAction)]
#[worth(
    name = "plan.edit",
    writes(Task, BlockedBy, Note, Mentions, Part, ChangeOrder, Affects)
)]
pub struct PlanEdit {}

worth_program! {
    pub struct Plan;
    name: "plan.core",
    version: 1,



    declare: [TaskIntegrity, ReleaseGate, Task, Note, Part, ChangeOrder, PlanEdit, BlockedBy, Mentions, Affects],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A fresh planning home.
pub fn plan_home() -> Home<Plan> {
    let media = worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new());
    Home::<Plan>::open(media, config()).unwrap().0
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

/// Runs `write` as one plan edit on the session's branch.
pub fn edit<R>(
    session: &Session<Plan>,
    mut write: impl FnMut(&mut worth_query_host::Draft<'_, Plan, PlanEdit>) -> Result<R, Error>,
) -> Result<R, Error> {
    session
        .act(Run::fresh(session.principal(), PlanEdit {}), |draft, _| {
            write(draft)
        })
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
}

pub fn task(title: &str, done: bool) -> Task {
    Task {
        title: text(title),
        done,
    }
}

/// Whether `outcome` is `rule` refusing with `message`.
pub fn refused_by<T: std::fmt::Debug>(outcome: Result<T, Error>, rule: &str, message: &str) {
    match outcome {
        Err(Error::Invariant {
            rule: by,
            message: why,
        }) => {
            assert_eq!((by, &*why), (rule, message));
        }
        other => panic!("expected `{rule}` to refuse, got {other:?}"),
    }
}
