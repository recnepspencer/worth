//! Invariants that read along paths of relations: a typed `FollowPath`
//! joins each hop to the entity the path stands on, assembly admits paths
//! of one to four hops and refuses a longer one, one through a hop whose
//! declaration joins other entities, and one followed twice; a check reads
//! the rows a path reaches only along a path it follows, and an ordinary row
//! scope cannot read the prior image available to changed-row checks.

use worth_query_decl::lowering::{
    ChangedKey, Follow, Prior, Row, RuleDecl, Value, WorthEntity, WorthInvariant, WorthRelation,
    WorthRow,
};
use worth_query_decl::FollowPath;
use worth_query_decl::{
    lowering::ChangedRow, lowering::FieldDecl, lowering::ProgramParts, lowering::RelationDecl,
    lowering::StoredRow, EntityId, Error, ProgramDecl, Scope, ScopeKey, ScopeRows, Violation,
    WorthEntity,
};

use super::no_lookups;
use super::relation_rules::{BlockedBy, Milestone, PartOf, Task};

#[derive(WorthEntity)]
#[worth(name = "plan.project")]
pub struct Project {
    pub archived: bool,
}

/// A milestone belongs to a project.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.in_project", from = Milestone, to = Project)]
pub struct InProject;

/// Typed from milestones to projects, declared from tasks.
pub struct ForgedInProject;

impl WorthRow for ForgedInProject {
    type Kind = ();
    const ROW_NAME: &'static str = "plan.forged_in_project";
    const VERSION: u16 = 1;
    const FIELDS: &'static [FieldDecl] = &[];

    fn into_slots(self) -> Result<Vec<Option<Value>>, Error> {
        Ok(Vec::new())
    }

    fn from_slots(_: &[Option<Value>]) -> Result<Self, Error> {
        Ok(Self)
    }
}

impl WorthRelation for ForgedInProject {
    type From = Milestone;
    type To = Project;
    const RELATION: RelationDecl =
        RelationDecl::new("plan.forged_in_project", 1, "plan.task", "plan.project");
}

const TO_PROJECT: FollowPath<Task, Project> =
    FollowPath::targets::<PartOf>().then_targets::<InProject>();

const BLOCKERS_PROJECT: FollowPath<Task, Project> = FollowPath::targets::<BlockedBy>()
    .then_targets::<BlockedBy>()
    .then_targets::<PartOf>()
    .then_targets::<InProject>();

/// A rule over tasks following `FOLLOWS`: a done task reaches no archived
/// project along `TO_PROJECT`.
pub struct Along<const N: usize>;

macro_rules! along {
    ($n:literal, $name:literal, [$($follow:expr),*]) => {
        impl WorthInvariant for Along<$n> {
            const NAME: &'static str = $name;
            type Entity = Task;
            const FOLLOWS: &'static [Follow<Task>] = &[$($follow),*];

            fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
                Scope::row(changed.entity())
            }

            fn check(_: &Scope<Task>, tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
                tasks.iter().try_for_each(open_projects)
            }
        }
    };
}

fn open_projects(task: Row<'_, Task>) -> Result<(), Violation> {
    let archived = |project: Row<'_, Project>| project.get(Project::ARCHIVED);
    if task.get(Task::DONE)? && task.reached(TO_PROJECT)?.any(archived)? {
        return Err(Violation::new("a done task's project is archived"));
    }
    Ok(())
}

along!(1, "plan.project_open", [TO_PROJECT.follow()]);
along!(
    2,
    "plan.four_hops",
    [TO_PROJECT.follow(), BLOCKERS_PROJECT.follow()]
);
along!(
    3,
    "plan.five_hops",
    [FollowPath::targets::<BlockedBy>()
        .then_targets::<BlockedBy>()
        .then_targets::<BlockedBy>()
        .then_targets::<PartOf>()
        .then_targets::<InProject>()
        .follow()]
);
along!(
    4,
    "plan.forged_hop",
    [FollowPath::targets::<PartOf>()
        .then_targets::<ForgedInProject>()
        .follow()]
);
along!(
    5,
    "plan.path_twice",
    [TO_PROJECT.follow(), TO_PROJECT.follow()]
);
along!(
    6,
    "plan.first_hop_only",
    [worth_query_decl::FollowPath::targets::<PartOf>().follow()]
);

/// Reads how a task stood before the movement.
pub struct ReadsBefore;

impl ::worth_query_decl::__macro::WorthDeclaration for ReadsBefore {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for ReadsBefore {
    const NAME: &'static str = "plan.reads_before";
    type Entity = Task;
    const FOLLOWS: &'static [Follow<Task>] = &[];

    fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Task>, tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
        for task in tasks.iter() {
            task.before()?;
        }
        Ok(())
    }
}

const ENTITIES: &[worth_query_decl::lowering::EntityDecl] =
    &[Task::ENTITY, Milestone::ENTITY, Project::ENTITY];
const RELATIONS: &[RelationDecl] = &[
    BlockedBy::RELATION,
    PartOf::RELATION,
    InProject::RELATION,
    ForgedInProject::RELATION,
];
const PARTS: ProgramParts = ProgramParts::new().entities(ENTITIES).relations(RELATIONS);

fn refused_as(parts: &ProgramParts, item: &str, reason: &str) {
    match ProgramDecl::assemble("plan.program", 1, parts) {
        Err(Error::InvalidDeclaration {
            item: found,
            reason: why,
        }) => {
            assert_eq!(found, item);
            assert!(why.contains(reason), "`{why}` should mention `{reason}`");
        }
        other => panic!("expected a refusal of `{item}`, got {other:?}"),
    }
}

#[test]
fn a_path_of_joined_hops_up_to_four_assembles() {
    const LAWFUL: ProgramParts =
        PARTS.rules(&[RuleDecl::of::<Along<1>>(), RuleDecl::of::<Along<2>>()]);
    ProgramDecl::assemble("plan.program", 1, &LAWFUL).expect("every hop joins");
    let follows = RuleDecl::of::<Along<2>>().follows();
    let hops: Vec<_> = follows[1].hops().map(|hop| hop.relation()).collect();
    assert_eq!(
        hops,
        [
            "plan.blocked_by",
            "plan.blocked_by",
            "plan.part_of",
            "plan.in_project"
        ]
    );
    assert_eq!(
        (follows[1].depth(), follows[1].neighbor()),
        (4, "plan.project")
    );
}

#[test]
fn a_path_past_four_hops_through_a_forged_hop_or_twice_is_refused() {
    const FIVE: ProgramParts = PARTS.rules(&[RuleDecl::of::<Along<3>>()]);
    refused_as(&FIVE, "plan.five_hops", "1 to 4 hops; this one takes more");
    const FORGED: ProgramParts = PARTS.rules(&[RuleDecl::of::<Along<4>>()]);
    refused_as(
        &FORGED,
        "plan.forged_hop",
        "does not join `plan.milestone` to `plan.project`",
    );
    const TWICE: ProgramParts = PARTS.rules(&[RuleDecl::of::<Along<5>>()]);
    refused_as(&TWICE, "plan.path_twice", "followed the same way twice");
}

const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(1);

fn task(done: bool) -> StoredRow {
    let id = EntityId::new(Task::ENTITY.table(), 1, 0);
    let title = Some(Value::text("task"));
    StoredRow::new(id, SCOPE, vec![title, Some(Value::Bool(done))])
}

fn project(slot: u64, archived: bool) -> StoredRow {
    let id = EntityId::new(Project::ENTITY.table(), slot, 0);
    StoredRow::new(id, SCOPE, vec![Some(Value::Bool(archived))])
}

fn decide(rule: RuleDecl, row: StoredRow) -> Result<(), Error> {
    let scope = rule.prepare(&ChangedRow::new(row.entity(), SCOPE))?;
    rule.check(scope, &[row], no_lookups())
}

fn refused(outcome: Result<(), Error>, says: &str) {
    match outcome {
        Err(Error::RuleViolated { message, .. }) => {
            assert!(message.contains(says), "`{message}` should say `{says}`");
        }
        other => panic!("expected a refusal saying `{says}`, got {other:?}"),
    }
}

#[test]
fn a_check_reads_the_rows_a_path_reaches_only_along_a_path_it_follows() {
    let rule = RuleDecl::of::<Along<1>>();
    let reaching =
        |archived| task(true).with_neighbors(vec![vec![project(2, false), project(3, archived)]]);
    decide(rule, reaching(false)).unwrap();
    refused(decide(rule, reaching(true)), "project is archived");
    // A path's end rows are rows of its end entity, never of a hop between.
    let id = EntityId::new(Milestone::ENTITY.table(), 4, 0);
    let milestone = StoredRow::new(id, SCOPE, vec![Some(Value::Bool(true))]);
    let through = task(true).with_neighbors(vec![vec![milestone]]);
    assert!(matches!(decide(rule, through), Err(Error::Value(_))));
    // Following the first hop alone never reads along the whole path.
    let first_hop = task(true).with_neighbors(vec![vec![]]);
    refused(
        decide(RuleDecl::of::<Along<6>>(), first_hop),
        "`plan.part_of` Out, then `plan.in_project` Out without following it",
    );
}

#[test]
fn a_row_scope_refuses_prior_images_and_points_to_the_changed_scope() {
    let rule = RuleDecl::of::<ReadsBefore>();
    refused(decide(rule, task(true)), "Scope::changed()");
    let stood = task(true).with_prior(Prior::Stood(Box::new(project(1, true))));
    assert!(matches!(decide(rule, stood), Err(Error::Value(_))));
}
