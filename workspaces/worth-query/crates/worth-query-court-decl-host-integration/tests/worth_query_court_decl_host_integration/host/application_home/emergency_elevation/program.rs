//! A Home that installs the shared governed authorization graph.

use super::super::correction_material::program::{LabelDelivery, LabelFeature, LabelSurface};
use super::fixture::{self, IdentityExecutionSchema as Schema};
use super::shared_reviews::Handler;
use super::*;
use fixture::authorization_world_installation as seeds;
use fixture::routine_review::RecordReview;
use worth_query_decl::facade::{
    application_program::*,
    application_schema::{fragment::select_field, *},
};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryApplicationContribution, WorthQueryApplicationContributionSetup,
    },
    application_installation::{
        ApplicationBuildIdentity, WorthQueryApplicationLimits, WorthQueryApplicationProgramRoster,
    },
    branches::{BranchAuthorization, DisclosureScope},
    eligibility::WorthQueryEligibilityQuestion,
    forks::ForkAuthorization,
    primary_graph::{SignalConditionalEvaluationBudget, WorthQueryPrimaryGraphInstallationDenial},
    runtime::WorthQueryApplicationQueryResourceProfile,
    WorthQueryApplicationHome, WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
};

pub(super) struct ElevationSurface;

impl ApplicationSchemaContribution<Schema> for ElevationSurface {
    const IDENTITY: ApplicationSchemaContributionIdentity = LabelSurface::IDENTITY;
    type Members = <LabelSurface as ApplicationSchemaContribution<Schema>>::Members;
}

impl WorthQueryApplicationContribution<Schema> for ElevationSurface {
    type Configuration = ();

    fn configure(
        configuration: (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        LabelSurface::configure(configuration, setup)?;
        setup.handler::<RecordReview, _>(Handler)
    }
}

pub(super) struct ElevationProgram;
impl ApplicationProgramDefinition<Schema> for ElevationProgram {
    type Contributions = (ElevationSurface,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("worth.query.court.emergency_elevation.v1");

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<Schema, LabelFeature>()
            .action::<fixture::label_edit::LabelBinding, LabelDelivery>()
            .finish_action()
            .native_action::<fixture::program_required_binding::ProgramRequiredMutationBinding>()
            .finish_action()
            .native_action::<RecordReview>()
            .finish_action()
            .operation::<fixture::RequestCapabilityElevationOperation>()
            .operation::<fixture::ApproveCapabilityElevationOperation>()
            .operation::<fixture::capability::elevated::close::RevokeCapabilityElevationOperation>()
            .finish()]
    }
}

impl worth_query_host::InstallableProgram for ElevationProgram {
    type Schema = Schema;

    fn branch_authorization() -> Option<BranchAuthorization<Schema>> {
        Some(
            BranchAuthorization::reading(owner())
                .creating(owner())
                .merging(owner())
                .disclosing(
                    disclosure(),
                    WorthQueryEligibilityQuestion::new(
                        BranchContext,
                        fixture::ViewAccount::reference(),
                        fixture::capability::elevated::account_activity_query::session_binding::account_field(),
                        "account-1".to_owned(),
                    ),
                ),
        )
    }

    fn fork_authorization() -> Option<ForkAuthorization<Schema>> {
        Some(ForkAuthorization::forking(owner()))
    }
}

worth_query_decl::facade::worth_query_structured_value_binding!(
    BranchDenialBinding for () { identity: "worth.rust.unit" }
);

struct BranchContext;

impl ApplicationBindingContext<Schema> for BranchContext {
    type PrincipalBinding = fixture::IdentityBinding;
    type Mapping = fixture::ExternalMapping;
    type Principal = fixture::Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = BranchDenialBinding;
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.court.emergency_elevation.branch.v1";

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        Self::PrincipalBinding,
        Self::Mapping,
        Self::Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        fixture::IdentityBinding::reference()
    }
}

fn owner() -> WorthQueryEligibilityQuestion<
    Schema,
    BranchContext,
    fixture::ManageOwnership,
    fixture::PrincipalIdentityField,
> {
    WorthQueryEligibilityQuestion::new(
        BranchContext,
        fixture::ManageOwnership::reference(),
        select_field::<_, _, _, u64, _, _>(
            fixture::PrincipalRecords,
            fixture::Principal,
            fixture::PrincipalIdentity,
            "PrincipalIdentityField",
        ),
        1,
    )
}

pub(super) fn disclosure() -> DisclosureScope<Schema> {
    DisclosureScope::new()
        .entity(fixture::CapabilityElevation::reference())
        .entity(fixture::CapabilityReview::reference())
        .entity(fixture::Account::reference())
        .relation(fixture::CapabilityReviewResource::reference())
        .column(select_field::<_, _, _, String, _, _>(
            fixture::ExecutionRecords,
            fixture::Account,
            fixture::AccountPolicy,
            "AccountIdentity",
        ))
        .column(select_field::<_, _, _, String, _, _>(
            fixture::ExecutionRecords,
            fixture::CapabilityReview,
            fixture::CapabilityReviewFacts,
            "CapabilityReviewIdentity",
        ))
        .column(select_field::<_, _, _, String, _, _>(
            fixture::ElevationRecords,
            fixture::CapabilityElevation,
            fixture::CapabilityElevationFacts,
            "CapabilityElevationReason",
        ))
        .column(select_field::<
            _,
            _,
            _,
            <fixture::CapabilityElevationIdentity as fragment::RecordSelection>::Value,
            _,
            _,
        >(
            fixture::ElevationRecords,
            fixture::CapabilityElevation,
            fixture::CapabilityElevationFacts,
            "CapabilityElevationIdentity",
        ))
}

pub(super) type Home = WorthQueryApplicationHome<Schema, ElevationProgram>;

pub(super) fn open(
    path: Option<&std::path::Path>,
    clock: std::sync::Arc<worth_query_host::facade::runtime::time::ControlledTime>,
) -> Home {
    let declaration = Schema::declaration().unwrap();
    let location = path.map_or(WorthQueryApplicationHomeLocation::MemoryOnly, |path| {
        WorthQueryApplicationHomeLocation::Directory(path.to_owned())
    });
    let population = seeds::CapabilityGrantPopulation::Elevated(
        fixture::capability_elevation_seed::CapabilityElevationScenario::Active,
    );
    let request = WorthQueryApplicationHomeRequest::new(
        location,
        ApplicationProgramAuthoring::<Schema, ElevationProgram>::begin()
            .with_schema(&declaration)
            .validated_program()
            .unwrap(),
        WorthQueryApplicationProgramRoster::new(),
        declaration,
        ((),),
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        WorthQueryApplicationLimits::new(
            super::super::identity::world_resources(),
            WorthQueryApplicationQueryResourceProfile::default(),
            SignalConditionalEvaluationBudget::development(),
        ),
        move |_, graph, schema| {
            let principals = schema
                .principal_binding(fixture::IdentityBinding::reference())
                .unwrap();
            seeds::bind_principals(graph, &principals, 3);
            seeds::bind_query_graph(graph, "account", population);
            seeds::bind_authorization_relations(graph, &[("principal-1", "account-1")], false);
            seeds::bind_capability_population(graph, population);
            Ok(())
        },
    )
    .with_authorization_time_source(clock);
    let lease = super::super::checkpoint_capture::lease(256 * 1024 * 1024);
    with_bootstrap_advancement_from_request(
        worth_execution::ExecutionRequest::leased(&lease),
        |phase| request.open_in_advancement(&phase),
    )
    .unwrap()
    .unwrap()
}
