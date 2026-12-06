//! In-memory and Directory Home worlds for whole-result live subscription courts
//! and the 64-seed Differential Live-Subscription DST.
mod seed;
mod session_policy;
use seed::seed_board;

use super::mutations::*;
use super::queries::date;
use super::schema::*;
use std::path::PathBuf;
use worth_execution::{
    ExecutionAllocationPolicy, ExecutionRequest, ExecutionResourceLease, LeaseRequest,
};
use worth_foundational::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{application_program::*, authentication::*};
use worth_query_host::facade::application_entry::{
    WorthQueryApplicationLiveLimits, WorthQueryApplicationMutationOutcome,
    WorthQueryApplicationRequestExt,
};
use worth_query_host::facade::runtime::WorthQueryApplicationQueryResourceProfile;
use worth_query_host::facade::{
    application_contribution::*, application_installation::*, primary_graph::*,
    WorthQueryApplicationHome, WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
};
use worth_query_testkit_document_retention::facade::{
    document_retention_model::operator_identity::{
        authenticate_reviewer, operator_identity, request_scope, reviewer_identity,
    },
    document_world_resources::world_resources,
};

pub const BUILD_ID: &str = "7a7a7a7a-7a7a-7a7a-7a7a-7a7a7a7a7a7a";
pub const TODAY_CUTOFF_DAYS: i64 = 100;
pub const FUTURE_DUE_DAYS: i64 = 200;

pub struct Program;
pub struct BoardFeature;
impl ApplicationFeature<Schema> for BoardFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "live-whole-result.feature.v1";
}
impl ApplicationProgramDefinition<Schema> for Program {
    type Contributions = (Contribution,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("live-whole-result.program.v1");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<Schema, BoardFeature>()
            .native_action::<MutateBinding>()
            .finish_action()
            .finish()]
    }
}
impl WorthQueryApplicationContribution<Schema> for Contribution {
    type Configuration = ();
    fn configure(
        _: (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<MutateBinding, _>(MutateHandler)
    }
}

pub type Host = WorthQueryProgramApplicationRuntime<Schema, Program>;
pub type Home = WorthQueryApplicationHome<Schema, Program>;

#[derive(Clone, Debug)]
pub struct TaskSeed {
    pub key: u64,
    pub project: String,
    pub title: String,
    pub notes: Option<String>,
    pub status: String,
    pub due_days: Option<i64>,
}

pub fn live_limits() -> WorthQueryApplicationLiveLimits {
    WorthQueryApplicationLiveLimits::bounded(64, 64)
}

fn app_limits() -> WorthQueryApplicationLimits {
    WorthQueryApplicationLimits::new(
        world_resources(
            128,
            64 * 1024 * 1024,
            256,
            worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system(),
        ),
        WorthQueryApplicationQueryResourceProfile::new(std::num::NonZeroUsize::new(64).unwrap()),
        SignalConditionalEvaluationBudget::development(),
    )
}

pub fn install(tasks: &[TaskSeed], blocked_by: &[(u64, u64)]) -> Host {
    let tasks = tasks.to_vec();
    let blocked_by = blocked_by.to_vec();
    in_memory_program(
        ApplicationProgramAuthoring::<Schema, Program>::begin()
            .validated_program()
            .unwrap(),
        Schema::declaration().unwrap(),
        ((),),
        ApplicationBuildIdentity::parse(BUILD_ID).unwrap(),
        app_limits(),
        move |_, graph, installed| seed_board(graph, installed, &tasks, &blocked_by),
    )
    .expect("live-whole-result board installs")
}

fn home_lease<'a>(
    scope: &'a worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope,
) -> ExecutionResourceLease<'a> {
    ExecutionResourceLease::serial(LeaseRequest {
        policy: ExecutionRequestPolicy::new(
            ExecutionPosture::Serial,
            DeterminismContract::CanonicalBitwise,
            ExecutionBudget::new(std::num::NonZeroUsize::MIN, None, None),
        ),
        cancellation: scope.cancellation().execution_token(),
        deadline: scope.deadline(),
    })
    .expect("home lease admits")
}

pub fn open_directory_home(dir: PathBuf, tasks: &[TaskSeed], blocked_by: &[(u64, u64)]) -> Home {
    open_inspection_home(
        WorthQueryApplicationHomeLocation::Directory(dir),
        tasks,
        blocked_by,
    )
}

pub(super) fn open_inspection_home(
    location: WorthQueryApplicationHomeLocation,
    tasks: &[TaskSeed],
    blocked_by: &[(u64, u64)],
) -> Home {
    let tasks = tasks.to_vec();
    let blocked_by = blocked_by.to_vec();
    let declaration = Schema::declaration().unwrap();
    let validated = ApplicationProgramAuthoring::<Schema, Program>::begin()
        .with_schema(&declaration)
        .validated_program()
        .unwrap();
    let req = WorthQueryApplicationHomeRequest::new(
        location,
        validated,
        WorthQueryApplicationProgramRoster::new(),
        declaration,
        ((),),
        ApplicationBuildIdentity::parse(BUILD_ID).unwrap(),
        app_limits(),
        move |_, graph, installed| seed_board(graph, installed, &tasks, &blocked_by),
    );
    let scope = request_scope();
    let lease = home_lease(&scope);
    let execution = ExecutionRequest::leased(&lease);
    with_bootstrap_advancement_from_request(execution, |phase| req.open_in_advancement(&phase))
        .expect("bootstrap advancement opens")
        .expect("directory home opens")
}

pub fn close_directory_home(home: Home) {
    let scope = request_scope();
    let lease = home_lease(&scope);
    let execution = ExecutionRequest::leased(&lease);
    let _closed = home
        .close(&execution)
        .expect("directory home closes cleanly");
}

pub fn run_mutate(
    host: &Host,
    input: MutateLiveBoard,
    idem: u64,
) -> WorthQueryApplicationCommitReceipt {
    let scope = request_scope();
    let admin = authenticate_reviewer(host.installed_schema(), &scope);
    run_mutate_as(host, &admin, &scope, input, idem)
}

pub fn run_mutate_as(
    host: &Host,
    admin: &worth_query_host::facade::admission::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<
        Schema,
    >,
    scope: &worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope,
    input: MutateLiveBoard,
    idem: u64,
) -> WorthQueryApplicationCommitReceipt {
    let outcome = host
        .runtime()
        .request(admin, scope)
        .advanced()
        .mutate(input)
        .without_source()
        .idempotency(&idem)
        .execute_in_program(host, ExecutionAllocationPolicy::SystemAllocation)
        .expect("board mutation executes");
    match outcome {
        WorthQueryApplicationMutationOutcome::<_, Mutated>::Committed { receipt, .. } => receipt,
        other => panic!("expected Committed mutation outcome, got {other:?}"),
    }
}

pub fn run_mutate_in_advancement(
    phase: &WorthQueryAdvancementPhase<'_>,
    host: &Host,
    input: MutateLiveBoard,
    idem: u64,
) -> WorthQueryApplicationCommitReceipt {
    let scope = request_scope();
    let admin = authenticate_reviewer(host.installed_schema(), &scope);
    let outcome = host
        .runtime()
        .request(&admin, &scope)
        .advanced()
        .mutate(input)
        .without_source()
        .idempotency(&idem)
        .execute_in_program_in_advancement(phase, host)
        .expect("in-advancement board mutation executes");
    match outcome {
        WorthQueryApplicationMutationOutcome::<_, Mutated>::Committed { receipt, .. } => receipt,
        other => panic!("expected Committed in-advancement mutation outcome, got {other:?}"),
    }
}
