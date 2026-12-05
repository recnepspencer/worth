//! The board program and its seed: a contractor staffs one sprint of public
//! tasks; a confidential sprint plans the rest. Hours are a MonotonicCounter
//! and citations an AdditiveSet, so concurrent branches add up.
use std::path::Path;
use std::time::Duration;

use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::branches::{BranchAuthorization, MergePolicies, SetDiscipline};
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema, eligibility::WorthQueryEligibilityQuestion,
    primary_graph::*, worth_query_application_program, WorthQueryHomeConfig,
};
use worth_query_host::Home;

use super::access::*;
use super::handler::{LogHoursHandler, OpenTaskHandler, RelabelHandler};
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(BoardMethod);
worth_query_decl::facade::worth_query_authentication_audience!(BoardAudience);
worth_query_decl::facade::worth_query_principal_issuer!(BoardIssuer);

pub const PUBLIC_SPRINT: &str = "sprint-q4";
pub const SECRET_SPRINT: &str = "exec-secret";
pub const PUBLIC_TASKS: [&str; 2] = ["UX-1", "OPS-1"];
pub const SECRET_TASK: &str = "EXEC-201";
/// The memo `OPS-1` cites, which has no unique key.
pub const MEMO: &str = "standup";

worth_query_application_program! {
    pub program BoardProgram for BoardSchema {
        identity: "worth-devtools.board.program.v1",
        contribution: BoardContribution {
            identity: "worth-devtools.board.contribution.v1",
            members: [Records, MemberBinding, BoardAccess],
        },
        managed_indexes: [TitleIndex],
        feature: BoardFeature => BoardDefinition / BoardRuntime {
            identity: "worth-devtools.board.feature.v1",
            query(ReadSprintBinding) { definition: ReadSprintQuery::definition(); };
            action open(OpenTaskBinding, TaskOpened, OpenTaskHandler) as OpenTaskAction {};
            action relabel(RelabelBinding, TaskRelabelled, RelabelHandler) as RelabelAction {};
            action log(LogHoursBinding, HoursLogged, LogHoursHandler) as LogHoursAction {};
        }
    }
}

/// The owner governs every branch; a contractor browses the board and
/// reaches its staffed sprint and every task that sprint plans.
impl worth_query_host::InstallableProgram for BoardProgram {
    type Schema = BoardSchema;

    fn branch_authorization() -> Option<BranchAuthorization<BoardSchema>> {
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .deleting(governs())
                .tagging(governs())
                .merging(governs())
                .administering(governs())
                .disclosing(board(), browses())
                .reaching(TaskRow::COL.task_id, |task| {
                    WorthQueryEligibilityQuestion::new(
                        Desk,
                        WorkOnTask::reference(),
                        TaskRow::COL.task_id,
                        task,
                    )
                })
                .reaching(SprintRow::COL.sprint_id, |sprint| {
                    WorthQueryEligibilityQuestion::new(
                        Desk,
                        StaffSprint::reference(),
                        SprintRow::COL.sprint_id,
                        sprint,
                    )
                }),
        )
    }

    fn merge_policies() -> MergePolicies<BoardSchema> {
        MergePolicies::new()
            .monotonic_counter(TaskRow::COL.hours)
            .additive_set(Cites::reference(), SetDiscipline::UnionOnly)
    }
}

fn identity(subject: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(BoardIssuer, subject)
        .expect("a subject names an identity")
}

fn key<Entity>(value: &str) -> WorthQueryApplicationEntityKey<BoardSchema, Entity> {
    WorthQueryApplicationEntityKey::new(value.to_owned()).expect("a key encodes")
}

type Bootstrap = WorthQueryPrimaryGraphBootstrap<BoardSchema>;
type Seeded = Result<(), WorthQueryPrimaryGraphInstallationDenial>;

fn seed(
    graph: &mut Bootstrap,
    installed: &WorthQueryInstalledApplicationSchema<BoardSchema>,
) -> Seeded {
    let binding = installed
        .principal_binding(MemberBinding::reference())
        .expect("members bind");
    let (enabled, disabled) =
        (WorthQueryPrincipalMappingStatus::Enabled, WorthQueryPrincipalMappingStatus::Disabled);
    // A revoked member's mapping is disabled: every write it tries is refused.
    for (subject, id, status) in
        [("owner", OWNER, enabled), ("contractor", CONTRACTOR, enabled), ("revoked", 3, disabled)]
    {
        let principal = WorthQueryApplicationPrincipalKey::new(subject).expect("a principal key");
        graph.bind_principal(&binding, principal, id, identity(subject), status)?;
    }
    for sprint in [PUBLIC_SPRINT, SECRET_SPRINT] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Sprint::reference(), key(sprint))
                .field(SprintRow::COL.sprint_id, sprint.to_owned()),
        )?;
    }
    link(graph, Staffs::reference(), "contractor", PUBLIC_SPRINT)?;
    for task in PUBLIC_TASKS {
        seed_task(graph, PUBLIC_SPRINT, task)?;
    }
    seed_task(graph, SECRET_SPRINT, SECRET_TASK)?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Memo::reference(), key(MEMO))
            .field(MemoRow::COL.text, MEMO.to_owned()),
    )?;
    link(graph, Cites::reference(), "OPS-1", MEMO)?;
    link(graph, Blocks::reference(), "UX-1", "OPS-1")
}

fn seed_task(graph: &mut Bootstrap, sprint: &str, task: &str) -> Seeded {
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Task::reference(), key(task))
            .field(TaskRow::COL.task_id, task.to_owned())
            .field(TaskRow::COL.label, format!("label-{task}"))
            .field(TaskRow::COL.hours, 3),
    )?;
    link(graph, Plans::reference(), sprint, task)
}

fn link<Relation, From, To>(
    graph: &mut Bootstrap,
    relation: ApplicationRelationRef<BoardSchema, Relation, From, To>,
    from: &str,
    to: &str,
) -> Seeded {
    let name = format!("{from}-{to}");
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        relation,
        name,
        key(from),
        key(to),
    ))
}

/// Opens the board as a Directory Home at `path`, whose commits are recorded.
pub fn open(path: &Path, clock: &WorthQueryAdmissionClock) -> Home<BoardProgram> {
    let build = ApplicationBuildIdentity::parse("7d7d7d7d-7d7d-4d7d-8d7d-7d7d7d7d7d7d")
        .expect("a build id");
    let runtime = BoardRuntime::new(OpenTaskHandler, RelabelHandler, LogHoursHandler);
    let config = WorthQueryHomeConfig::new(build, (runtime,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    Home::open_directory(path, config)
        .unwrap_or_else(|denial| panic!("the board Home opens: {denial}"))
}

pub fn local_principal(subject: &str) -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity(subject),
        BoardAudience,
        BoardMethod,
        Duration::from_secs(600),
    )
    .expect("a local principal")
}
