use super::{direct_input::*, operations::*, schema::*};
use std::{path::Path, time::Duration};
use worth_query_decl::facade::{
    application_program::*,
    application_schema::{fragment::*, *},
    authentication::*,
    WorthQueryFeature, WorthQueryProgram,
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::*, application_contribution::*,
        application_installation::ApplicationBuildIdentity, branches::BranchAuthorization,
        domain::WorthQueryInstalledApplicationSchema, eligibility::WorthQueryEligibilityQuestion,
        forks::ForkAuthorization, primary_graph::*, WorthQueryHomeConfig,
    },
    Home, InstallableProgram,
};

worth_query_decl::facade::worth_query_authentication_method!(Method);
worth_query_decl::facade::worth_query_authentication_audience!(Audience);
worth_query_decl::facade::worth_query_principal_issuer!(Issuer);

pub const INHERITING: u64 = 1;
pub const OVERRIDING: u64 = 2;
pub const SHARED: u64 = 3;
pub const OVERRIDE: u64 = 4;
pub const UNRELATED: u64 = 5;

#[derive(WorthQueryFeature)]
#[worth_query(schema = Schema, identity = "coupled-ledger.authored", provides(AuthoredOutput),
    actions((SetInputBinding, InputSet), (DirectInputBinding, InputChanged)))]
pub struct Authored;

pub struct Derived;
impl ApplicationFeature<Schema> for Derived {
    type Inputs = ApplicationFeatureInputList<DerivedInput, ApplicationFeatureInputLeaf>;
    const IDENTITY: &'static str = "coupled-ledger.derived";
}

type Readiness = WorthQueryProducerReadiness<Derived, Producer>;
impl WorthQueryFeatureReadiness<Schema> for Derived {
    fn delivery() -> impl worth_query_decl::facade::application_schema::fragment::RecordSelection {
        OutputRow::COL.value
    }
}
impl ApplicationFeatureDefinition<Schema> for Derived {
    type Outputs = Root;

    fn declare_members(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        schema.in_feature(Self::IDENTITY, Self::members)
    }

    fn members(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        schema.query::<ReadOwnerQuery>().query::<ReadOutputQuery>()
    }

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<Schema, Self>()
            .conditional_mutation::<RefreshBinding>()
            .finish()]
    }
}

pub struct AuthoredOutput;
impl ApplicationOutputPort<Schema, Authored> for AuthoredOutput {
    type Value = OwnerView;
    const IDENTITY: &'static str = "authored-output";
}

pub struct DerivedInput;
impl ApplicationInputPort<Schema, Derived> for DerivedInput {
    type Value = OwnerView;
    const IDENTITY: &'static str = "derived-input";
    const REQUIRED: bool = true;
}

pub struct RefreshOwner;
impl ApplicationConnectionIdentity for RefreshOwner {
    const IDENTITY: &'static str = "coupled-ledger.refresh-owner";
}
impl ApplicationOccurrenceConnectionBinding<Schema, Authored, Derived> for RefreshOwner {}
impl WorthQueryApplicationRequiredOutputConnection<Schema> for RefreshOwner {
    type Source = SetInputBinding;
    type Demand = Demand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;

    fn demand_from_source(
        input: &SetInput,
    ) -> Result<Demand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(Demand(input.owner))
    }
}
impl WorthQueryApplicationRequiredOutputSource<Schema, RefreshOwner> for SetInputBinding {
    fn demand_from_source(
        input: &SetInput,
    ) -> Result<Demand, WorthQueryRequiredOutputConnectionDenial> {
        <RefreshOwner as WorthQueryApplicationRequiredOutputConnection<Schema>>::demand_from_source(
            input,
        )
    }
}

pub type Root = ApplicationOutputGraph<
    ApplicationConnectionRef<Schema, Authored, AuthoredOutput, Derived, DerivedInput, RefreshOwner>,
    ApplicationOutputLeaf,
>;

fn branch_access() -> ApplicationAbilityRef<Schema, Contracts, Principal> {
    ApplicationAbilityRef::from_schema_identifiers("AccessBranches", "Principal")
}

pub struct Contracts;
impl Registration<Schema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        let principal = Principal::reference();
        let branch_access = branch_access();
        let policy =
            ApplicationPolicyRef::<Schema, Contracts>::from_schema_identifier("BranchAccess");
        let path = ApplicationAuthorizationPathBuilder::from_principal(principal).allow(principal);
        Ok(Derived::declare_members(Authored::declare_members(schema))
            .policy(policy)
            .ability(branch_access)
            .ability_policy(branch_access, policy, [path])
            .declared_operation::<SetInputOp>(
                SetInputOp::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .application_mutation_binding::<SetInputBinding>()
            .declared_operation::<DirectInputOp>(
                DirectInputOp::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .application_mutation_binding::<DirectInputBinding>()
            .declared_operation::<RefreshOp>(
                RefreshOp::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .application_mutation_binding::<RefreshBinding>())
    }
}

pub struct Contribution;
impl ApplicationSchemaContribution<Schema> for Contribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("coupled-ledger.contribution");
    type Members = (Records, PrincipalBinding, Contracts);
}
impl WorthQueryApplicationContribution<Schema> for Contribution {
    type Configuration = ();

    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.producer::<Producer>()?;
        contracts.conditional::<Readiness>()?;
        Ok(())
    }

    fn configure(
        _: (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<SetInputBinding, _>(SetInputHandler)?;
        setup.handler::<DirectInputBinding, _>(DirectInputHandler)?;
        setup.handler::<RefreshBinding, _>(RefreshHandler)?;
        setup.producer::<Producer>(RefreshHandler)?;
        setup.conditional::<Readiness>(())
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(schema = Schema, identity = "coupled-ledger.program", contributions = (Contribution,),
    features = (Authored, Derived), rules = ApplicationRuleLeaf)]
pub struct Program;

impl InstallableProgram for Program {
    type Schema = Schema;
}

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(Issuer, "operator").unwrap()
}

pub fn local_principal() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(identity(), Audience, Method, Duration::from_secs(600))
        .unwrap()
}

fn key<Entity>(id: u64) -> WorthQueryApplicationEntityKey<Schema, Entity> {
    WorthQueryApplicationEntityKey::new(id.to_string()).unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    installed: &WorthQueryInstalledApplicationSchema<Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &installed
            .principal_binding(PrincipalBinding::reference())
            .unwrap(),
        WorthQueryApplicationPrincipalKey::new("operator").unwrap(),
        1_u64,
        identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for (id, value) in [(SHARED, 10), (OVERRIDE, 100), (UNRELATED, 1000)] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Input::reference(), key(id))
                .field(InputRow::COL.id, id)
                .field(InputRow::COL.value, value),
        )?;
    }
    for (id, input) in [(INHERITING, SHARED), (OVERRIDING, OVERRIDE)] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Owner::reference(), key(id))
                .field(OwnerRow::COL.id, id)
                .field(OutputRow::COL.value, 0),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            UsesInput::reference(),
            format!("input-for-{id}"),
            key(id),
            key(input),
        ))?;
    }
    Ok(())
}

pub fn open(path: Option<&Path>, clock: &WorthQueryAdmissionClock) -> Home<Program> {
    match path {
        Some(path) => Home::open_directory(path, config(clock)),
        None => Home::open_memory(config(clock)),
    }
    .expect("the coupled ledger Home opens")
}

pub(super) fn config(
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryHomeConfig<'static, Schema, Program> {
    let build = ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap();
    let access =
        || WorthQueryEligibilityQuestion::new(Context, branch_access(), PrincipalRow::COL.id, 1);
    WorthQueryHomeConfig::new(build, ((),))
        .with_branch_authorization(
            BranchAuthorization::reading(access())
                .creating(access())
                .merging(access())
                .deleting(access()),
        )
        .with_fork_authorization(ForkAuthorization::forking(access()))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed))
}
