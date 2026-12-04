//! The board program and its seed: five public tasks a contractor's sprint
//! plans, and as many confidential ones as a court asks for in another.
use std::path::Path;
use std::time::Duration;

use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::branches::BranchAuthorization;
use worth_query_host::facade::{
    admission::authenticated_principal::*,
    application_contribution::{
        WorthQueryApplicationContributionContracts, WorthQueryApplicationContributionSetup,
        WorthQueryFeatureDefinition,
    },
    application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema,
    eligibility::WorthQueryEligibilityQuestion,
    primary_graph::*,
    worth_query_application_program, WorthQueryApplicationHome, WorthQueryHomeConfig,
};

use super::access::*;
pub use super::access::{CONTRACTOR, OWNER};
use super::handler::{OpenTaskHandler, RelabelHandler};
use super::schema::*;
use super::{secret_tasks, MEMO, PUBLIC, PUBLIC_SPRINT, SECRET_SPRINT};

worth_query_decl::facade::worth_query_authentication_method!(BoardMethod);
worth_query_decl::facade::worth_query_authentication_audience!(BoardAudience);
worth_query_decl::facade::worth_query_principal_issuer!(BoardIssuer);

pub struct BoardFeature;
impl ApplicationFeature<BoardSchema> for BoardFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "governed-inspect.dx.feature.v1";
}

worth_query_application_program! {
    pub feature BoardActions<BoardSchema> for BoardFeature => BoardRuntime {
        action open(OpenTaskBinding, TaskOpened, OpenTaskHandler) as OpenTaskAction {};
        action relabel(RelabelBinding, TaskRelabelled, RelabelHandler) as RelabelAction {};
    }
}

/// The actions, and the plan payload opening a task initializes.
pub struct BoardDefinition;

impl ApplicationFeatureDefinition<BoardSchema> for BoardDefinition {
    type Outputs = <BoardActions as ApplicationFeatureDefinition<BoardSchema>>::Outputs;
    fn members(
        schema: ApplicationSchemaDeclarationBuilder<BoardSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<BoardSchema> {
        <BoardActions as ApplicationFeatureDefinition<BoardSchema>>::members(schema)
            .operation_initialize_relation_field(OpenTaskOp::reference(), plan_points())
    }
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        <BoardActions as ApplicationFeatureDefinition<BoardSchema>>::feature_specs()
    }
}

impl Registration<BoardSchema> for BoardDefinition {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<BoardSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<BoardSchema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(<Self as ApplicationFeatureDefinition<BoardSchema>>::declare_members(builder))
    }
}

impl WorthQueryFeatureDefinition<BoardSchema> for BoardDefinition {
    type Configuration = BoardRuntime;
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<BoardSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        <BoardActions as WorthQueryFeatureDefinition<BoardSchema>>::contracts(contracts)
    }
    fn configure(
        runtime: BoardRuntime,
        setup: &mut WorthQueryApplicationContributionSetup<'_, BoardSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        <BoardActions as WorthQueryFeatureDefinition<BoardSchema>>::configure(runtime, setup)
    }
}

worth_query_application_program! {
    pub program BoardProgram for BoardSchema {
        identity: "governed-inspect.dx.program.v1",
        contribution: BoardContribution {
            identity: "governed-inspect.dx.contribution.v1",
            members: [Records, MemberBinding, BoardAccess],
        },
        feature_definition: BoardDefinition,
    }
}

pub type BoardHome = WorthQueryApplicationHome<BoardSchema, BoardProgram>;

/// The owner reads and governs every branch. A contractor browses the board,
/// reaching each sprint it staffs and each task such a sprint plans.
impl worth_query_host::InstallableProgram for BoardProgram {
    type Schema = BoardSchema;

    fn branch_authorization() -> Option<BranchAuthorization<BoardSchema>> {
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .merging(governs())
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
}

fn identity(subject: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(BoardIssuer, subject).unwrap()
}

fn key<Entity>(value: &str) -> WorthQueryApplicationEntityKey<BoardSchema, Entity> {
    WorthQueryApplicationEntityKey::new(value.to_owned()).unwrap()
}

type Bootstrap = WorthQueryPrimaryGraphBootstrap<BoardSchema>;
type Seeded = Result<(), WorthQueryPrimaryGraphInstallationDenial>;

fn seed(
    graph: &mut Bootstrap,
    installed: &WorthQueryInstalledApplicationSchema<BoardSchema>,
    secret: usize,
) -> Seeded {
    let binding = installed
        .principal_binding(MemberBinding::reference())
        .unwrap();
    for (subject, id) in [("owner", OWNER), ("contractor", CONTRACTOR)] {
        let principal = WorthQueryApplicationPrincipalKey::new(subject).unwrap();
        let enabled = WorthQueryPrincipalMappingStatus::Enabled;
        graph.bind_principal(&binding, principal, id, identity(subject), enabled)?;
    }
    for sprint in [PUBLIC_SPRINT, SECRET_SPRINT] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Sprint::reference(), key(sprint))
                .field(SprintRow::COL.sprint_id, sprint.to_owned()),
        )?;
    }
    link(graph, Staffs::reference(), "contractor", PUBLIC_SPRINT)?;
    for task in PUBLIC {
        seed_task(graph, PUBLIC_SPRINT, task)?;
    }
    for task in secret_tasks(secret) {
        seed_task(graph, SECRET_SPRINT, &task)?;
    }
    link(graph, Plans::reference(), SECRET_SPRINT, "OPS-1")?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Memo::reference(), key(MEMO))
            .field(MemoRow::COL.text, MEMO.to_owned()),
    )?;
    link(graph, Cites::reference(), "OPS-1", MEMO)?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Budget::reference(), key("B-1"))
            .field(BudgetRow::COL.budget_id, "B-1".to_owned())
            .field(BudgetRow::COL.amount, 100),
    )
}

/// `task`, planned by `sprint`; each aspect labels it differently.
fn seed_task(graph: &mut Bootstrap, sprint: &str, task: &str) -> Seeded {
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Task::reference(), key(task))
            .field(TaskRow::COL.task_id, task.to_owned())
            .field(TaskRow::COL.label, format!("facts-{task}"))
            .field(TaskRow::COL.hours, 3)
            .field(notes::TaskNotesRow::COL.label, format!("notes-{task}")),
    )?;
    link(graph, Plans::reference(), sprint, task)
}

fn link<Relation, From, To>(
    graph: &mut Bootstrap,
    relation: ApplicationRelationRef<BoardSchema, Relation, From, To>,
    from: &str,
    to: &str,
) -> Seeded {
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        relation,
        format!("{from}-{to}"),
        key(from),
        key(to),
    ))
}

/// Open the board at `path`, or in memory, with `secret` confidential tasks.
pub fn open(path: Option<&Path>, clock: &WorthQueryAdmissionClock, secret: usize) -> BoardHome {
    let build = ApplicationBuildIdentity::parse("6b6b6b6b-6b6b-4b6b-8b6b-6b6b6b6b6b6b").unwrap();
    let config =
        WorthQueryHomeConfig::new(build, (BoardRuntime::new(OpenTaskHandler, RelabelHandler),))
            .with_clock(clock.clone())
            .with_initial_state(move |_, graph, installed| seed(graph, installed, secret));
    match path {
        None => WorthQueryApplicationHome::open_memory(config),
        Some(path) => WorthQueryApplicationHome::open_directory(path, config),
    }
    .unwrap_or_else(|denial| panic!("the board Home opens: {denial}"))
}

pub fn principal(
    home: &BoardHome,
    clock: &WorthQueryAdmissionClock,
    subject: &str,
) -> WorthQueryAuthenticatedExternalPrincipal<BoardSchema> {
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    WorthQueryLocalProcessPrincipal::new(
        identity(subject),
        BoardAudience,
        BoardMethod,
        Duration::from_secs(600),
    )
    .unwrap()
    .admit(home.primary_graph().installed_schema(), clock.clone())
    .expect("local principal admits")
    .authenticate_local(&scope)
    .expect("local principal authenticates")
}
