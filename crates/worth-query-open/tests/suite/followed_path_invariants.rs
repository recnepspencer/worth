//! An invariant reads along a path of relations through the host: no done
//! task is part of a milestone of an archived project, two hops away.
//! Archiving the project, moving the milestone onto an archived project or
//! marking the task done is refused; a project no done task reaches
//! archives freely; and two branches that each keep the rule refuse to
//! merge into a world that breaks it, landing nothing.

use worth_query_decl::lowering::{ChangedKey, Follow, Row, WorthInvariant};
use worth_query_decl::FollowPath;
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, Scope, ScopeRows,
    Violation, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Acted, Draft, Error, GrantTarget, Run, Session, MAIN};

use super::fixture::{config, grant, text, OWNER, SCOPE};

#[derive(WorthEntity)]
#[worth(name = "work.task")]
pub struct Task {
    pub title: BoundedString<32>,
    pub done: bool,
}

#[derive(WorthEntity)]
#[worth(name = "work.milestone")]
pub struct Milestone {
    pub title: BoundedString<32>,
}

#[derive(WorthEntity)]
#[worth(name = "work.project")]
pub struct Project {
    pub archived: bool,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "work.part_of", from = Task, to = Milestone)]
pub struct PartOf;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "work.in_project", from = Milestone, to = Project)]
pub struct InProject;

const TO_PROJECT: FollowPath<Task, Project> =
    FollowPath::targets::<PartOf>().then_targets::<InProject>();

const RULE: &str = "work.live_projects";
const ARCHIVED: &str = "a done task's project is archived";

/// No done task reaches an archived project along `TO_PROJECT`.
pub struct LiveProjects;

impl ::worth_query_decl::__macro::WorthDeclaration for LiveProjects {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for LiveProjects {
    const NAME: &'static str = RULE;
    type Entity = Task;
    const FOLLOWS: &'static [Follow<Task>] = &[TO_PROJECT.follow()];

    fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Task>, tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
        for task in tasks.iter() {
            let archived = |p: Row<'_, Project>| p.get(Project::ARCHIVED);
            if task.get(Task::DONE)? && task.reached(TO_PROJECT)?.any(archived)? {
                return Err(Violation::new(ARCHIVED));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "work.op")]
#[repr(u8)]
pub enum WorkOp {
    SeedPlan {
        done: bool,
    } = 1,
    SetProjectArchived {
        project: EntityRef<Project>,
        archived: bool,
    } = 2,
    MoveMilestone {
        milestone: EntityRef<Milestone>,
        from: EntityRef<Project>,
        to: EntityRef<Project>,
    } = 3,
    SetTaskDone {
        task: EntityRef<Task>,
        done: bool,
    } = 4,
}

#[worth_query_host::action(
    name = "work.edit",
    writes(Task, Milestone, Project, PartOf, InProject)
)]
pub fn work_edit(w: &mut Draft<'_, Work, WorkEdit>, op: WorkOp) -> Result<Option<Plan>, Error> {
    match op {
        WorkOp::SeedPlan { done } => {
            let task = w.insert(Task {
                title: text("ship"),
                done,
            })?;
            let milestone = w.insert(Milestone {
                title: text("beta"),
            })?;
            let project = w.insert(Project { archived: false })?;
            let spare = w.insert(Project { archived: false })?;
            w.relate::<PartOf>(task, milestone)?;
            w.relate::<InProject>(milestone, project)?;
            Ok(Some(Plan {
                task,
                milestone,
                project,
                spare,
            }))
        }
        WorkOp::SetProjectArchived { project, archived } => {
            w.set(project, Project::ARCHIVED, archived)?;
            Ok(None)
        }
        WorkOp::MoveMilestone {
            milestone,
            from,
            to,
        } => {
            w.unrelate::<InProject>(milestone, from)?;
            w.relate::<InProject>(milestone, to)?;
            Ok(None)
        }
        WorkOp::SetTaskDone { task, done } => {
            w.set(task, Task::DONE, done)?;
            Ok(None)
        }
    }
}

worth_program! {
    pub struct Work;
    name: "work",



    declare: [LiveProjects, Task, Milestone, Project, WorkEdit, PartOf, InProject],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// An owner's session on a fresh home.
fn owner() -> Session<Work> {
    let home = worth_query_open::HomeBuilder::<Work>::new(
        worth_query_open::RamMedia::new(&worth_query_open::RamDisk::new()),
        config(),
    )
    .open()
    .unwrap()
    .0;
    let who = home
        .govern(|tx| tx.set_principal(b"owner", true))
        .unwrap()
        .0;
    grant(&home, ("owner", who), OWNER, GrantTarget::Scope(SCOPE));
    grant(&home, ("owner@main", who), OWNER, GrantTarget::Branch(MAIN));
    home.session(who).unwrap()
}

fn edit(session: &Session<Work>, op: WorkOp) -> Result<Option<Plan>, Error> {
    session
        .act(Run::fresh(WorkEdit { op }))
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
}

fn refused<T: std::fmt::Debug>(outcome: Result<T, Error>) {
    match outcome {
        Err(ref e) if e.invariant().is_some() => {
            let v = e.invariant().unwrap();
            assert_eq!((v.rule(), v.message()), (RULE, ARCHIVED));
        }
        other => panic!("expected `{RULE}` to refuse, got {other:?}"),
    }
}

#[derive(Debug)]
pub struct Plan {
    task: EntityRef<Task>,
    milestone: EntityRef<Milestone>,
    project: EntityRef<Project>,
    spare: EntityRef<Project>,
}

/// A task (done as given) part of a milestone in a live project, and a
/// spare project no task reaches.
fn plan(session: &Session<Work>, done: bool) -> Plan {
    edit(session, WorkOp::SeedPlan { done }).unwrap().unwrap()
}

#[test]
fn archiving_a_project_two_hops_from_a_done_task_is_refused() {
    let owner = owner();
    let plan = plan(&owner, true);
    refused(edit(
        &owner,
        WorkOp::SetProjectArchived {
            project: plan.project,
            archived: true,
        },
    ));
    edit(
        &owner,
        WorkOp::SetProjectArchived {
            project: plan.spare,
            archived: true,
        },
    )
    .unwrap();
    // The milestone moves onto the archived spare: its second hop changes.
    refused(edit(
        &owner,
        WorkOp::MoveMilestone {
            milestone: plan.milestone,
            from: plan.project,
            to: plan.spare,
        },
    ));
    // Reopening the task first lets the project archive.
    edit(
        &owner,
        WorkOp::SetTaskDone {
            task: plan.task,
            done: false,
        },
    )
    .unwrap();
    edit(
        &owner,
        WorkOp::SetProjectArchived {
            project: plan.project,
            archived: true,
        },
    )
    .unwrap();
    refused(edit(
        &owner,
        WorkOp::SetTaskDone {
            task: plan.task,
            done: true,
        },
    ));
}

#[test]
fn a_task_done_apart_from_its_project_archived_refuses_to_merge() {
    let owner = owner();
    let plan = plan(&owner, false);
    let feature = owner.branches().create("feature").unwrap();
    owner.branches().switch(feature).unwrap();
    edit(
        &owner,
        WorkOp::SetTaskDone {
            task: plan.task,
            done: true,
        },
    )
    .unwrap();
    owner.branches().switch(MAIN).unwrap();
    edit(
        &owner,
        WorkOp::SetProjectArchived {
            project: plan.project,
            archived: true,
        },
    )
    .unwrap();
    let head = owner.pin().unwrap().commit();
    let merged = owner.branches().merge_branch(feature, None, None);
    refused(merged);
    assert_eq!(
        owner.pin().unwrap().commit(),
        head,
        "nothing landed on main"
    );
}
