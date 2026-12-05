//! A concrete declared native Home program with genuine principal and account seed.
use super::application_runtime_surface as identity;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::facade::{application_program::*, application_schema::ApplicationSchema};
use worth_query_host::facade::{
    application_installation::{
        ApplicationBuildIdentity, WorthQueryApplicationLimits, WorthQueryApplicationProgramRoster,
    },
    primary_graph::SignalConditionalEvaluationBudget,
    runtime::{
        DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
        WorthQueryApplicationQueryResourceProfile,
    },
    WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
};

pub mod balance_query;
pub mod retirement;
pub use retirement::{request_with_handler_retirement_refusal, RefusingHomeProgram};
mod native_contribution;
pub mod schema;
use schema::HomeIdentitySchema;
pub mod native_mutation;
use native_contribution::HomeNativeSurface;
pub struct HomeProgram;
pub struct BalanceCompletion;
impl ApplicationActionDelivery<HomeIdentitySchema, native_mutation::SetBalanceBinding>
    for BalanceCompletion
{
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "worth.query.host.home.balance-completion.v1";
}
/// Delivery for the program's account registration action.
pub struct OpenAccountCompletion;
impl ApplicationActionDelivery<HomeIdentitySchema, native_mutation::OpenAccountBinding>
    for OpenAccountCompletion
{
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "worth.query.host.home.open-account-completion.v1";
}
pub struct IdentityFeature;
/// The program's source-completion balance action.
pub type BalanceAction = ApplicationActionReference<
    HomeIdentitySchema,
    ApplicationRootComposition,
    IdentityFeature,
    native_mutation::SetBalanceBinding,
    BalanceCompletion,
>;
impl ApplicationFeature<HomeIdentitySchema> for IdentityFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "worth.query.host.home-identity.feature.v1";
}
impl ApplicationProgramDefinition<HomeIdentitySchema> for HomeProgram {
    type Contributions = (HomeNativeSurface,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("worth.query.host.home-identity.program.v1");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![
            ApplicationFeatureSpec::root::<HomeIdentitySchema, IdentityFeature>()
                .action::<native_mutation::SetBalanceBinding, BalanceCompletion>()
                .finish_action()
                .action::<native_mutation::OpenAccountBinding, OpenAccountCompletion>()
                .finish_action()
                .finish(),
        ]
    }
}
impl worth_query_host::InstallableProgram for HomeProgram {
    type Schema = HomeIdentitySchema;
}

pub fn config(
    build: ApplicationBuildIdentity,
    clock: &worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock,
) -> worth_query_host::HomeConfig<'static, HomeIdentitySchema, HomeProgram> {
    worth_query_host::HomeConfig::new(build, (Arc::new(AtomicUsize::new(0)),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| schema::seed(graph, installed))
}

pub fn location() -> std::path::PathBuf {
    worth_harness::tooling::fixture_path::unique_path("query-directory-home")
}
pub fn request(
    location: std::path::PathBuf,
    build: ApplicationBuildIdentity,
    initialized: Arc<AtomicUsize>,
    contacts: Arc<AtomicUsize>,
) -> WorthQueryApplicationHomeRequest<'static, HomeIdentitySchema, HomeProgram> {
    request_with_initializer(location, build, contacts, move |_, graph, schema| {
        initialized.fetch_add(1, Ordering::SeqCst);
        schema::seed(graph, schema)
    })
}

pub fn request_with_initializer(
    location: std::path::PathBuf,
    build: ApplicationBuildIdentity,
    contacts: Arc<AtomicUsize>,
    initial_state: impl FnOnce(
            &worth_query_host::facade::application_contribution::WorthQueryBootstrapAdvancementPhase<
                '_,
            >,
            &mut worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphBootstrap<
                HomeIdentitySchema,
            >,
            &worth_query_host::facade::domain::WorthQueryInstalledApplicationSchema<
                HomeIdentitySchema,
            >,
        ) -> Result<
            (),
            worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial,
        > + 'static,
) -> WorthQueryApplicationHomeRequest<'static, HomeIdentitySchema, HomeProgram> {
    request_at_location_with_initializer(
        WorthQueryApplicationHomeLocation::Directory(location),
        build,
        contacts,
        lifecycle_limits(),
        initial_state,
    )
}

pub fn request_at_location(
    location: WorthQueryApplicationHomeLocation,
    build: ApplicationBuildIdentity,
    initialized: Arc<AtomicUsize>,
    contacts: Arc<AtomicUsize>,
) -> WorthQueryApplicationHomeRequest<'static, HomeIdentitySchema, HomeProgram> {
    request_at_location_with_initializer(
        location,
        build,
        contacts,
        lifecycle_limits(),
        move |_, graph, schema| {
            initialized.fetch_add(1, Ordering::SeqCst);
            schema::seed(graph, schema)
        },
    )
}

/// The Directory Home program under caller-selected limits.
pub fn request_with_limits(
    location: std::path::PathBuf,
    build: ApplicationBuildIdentity,
    contacts: Arc<AtomicUsize>,
    limits: WorthQueryApplicationLimits,
    initial_state: impl FnOnce(
            &worth_query_host::facade::application_contribution::WorthQueryBootstrapAdvancementPhase<
                '_,
            >,
            &mut worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphBootstrap<
                HomeIdentitySchema,
            >,
            &worth_query_host::facade::domain::WorthQueryInstalledApplicationSchema<
                HomeIdentitySchema,
            >,
        ) -> Result<
            (),
            worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial,
        > + 'static,
) -> WorthQueryApplicationHomeRequest<'static, HomeIdentitySchema, HomeProgram> {
    request_at_location_with_initializer(
        WorthQueryApplicationHomeLocation::Directory(location),
        build,
        contacts,
        limits,
        initial_state,
    )
}

fn request_at_location_with_initializer(
    location: WorthQueryApplicationHomeLocation,
    build: ApplicationBuildIdentity,
    contacts: Arc<AtomicUsize>,
    limits: WorthQueryApplicationLimits,
    initial_state: impl FnOnce(
            &worth_query_host::facade::application_contribution::WorthQueryBootstrapAdvancementPhase<
                '_,
            >,
            &mut worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphBootstrap<
                HomeIdentitySchema,
            >,
            &worth_query_host::facade::domain::WorthQueryInstalledApplicationSchema<
                HomeIdentitySchema,
            >,
        ) -> Result<
            (),
            worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial,
        > + 'static,
) -> WorthQueryApplicationHomeRequest<'static, HomeIdentitySchema, HomeProgram> {
    let declaration = HomeIdentitySchema::declaration().unwrap();
    WorthQueryApplicationHomeRequest::new(
        location,
        ApplicationProgramAuthoring::<HomeIdentitySchema, HomeProgram>::begin()
            .with_schema(&declaration)
            .validated_program()
            .unwrap(),
        WorthQueryApplicationProgramRoster::new(),
        declaration,
        (contacts,),
        build,
        limits,
        initial_state,
    )
}

fn lifecycle_limits() -> WorthQueryApplicationLimits {
    WorthQueryApplicationLimits::new(
        // Home lifecycle courts fund cold original-owner reads through the
        // public policy. Their scopes retain deadlines, and checkpoint
        // funding courts retain their explicit maintenance limits.
        identity::world_resources().with_execution_policy(ExecutionRequestPolicy::new(
            ExecutionPosture::Serial,
            DeterminismContract::CanonicalBitwise,
            ExecutionBudget::new(std::num::NonZeroUsize::MIN, None, None),
        )),
        WorthQueryApplicationQueryResourceProfile::default(),
        SignalConditionalEvaluationBudget::development(),
    )
}
