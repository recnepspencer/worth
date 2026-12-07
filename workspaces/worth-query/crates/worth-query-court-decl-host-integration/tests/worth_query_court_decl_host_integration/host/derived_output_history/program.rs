use super::{edit::*, producer::*, reader::*, schema::*};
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
        forks::ForkAuthorization, primary_graph::*, WorthQueryApplicationHome,
        WorthQueryHomeConfig,
    },
    InstallableProgram,
};

worth_query_decl::facade::worth_query_authentication_method!(Method);
worth_query_decl::facade::worth_query_authentication_audience!(Audience);
worth_query_decl::facade::worth_query_principal_issuer!(Issuer);

#[derive(WorthQueryFeature)]
#[worth_query(schema = Schema, identity = "derived-output-history.input", provides(InputPort),
    actions((SetInputBinding, InputSet), (ObserveSetBinding, SetObserved)))]
pub struct Authored;

pub struct InputPort;
impl ApplicationOutputPort<Schema, Authored> for InputPort {
    type Value = InputView;
    const IDENTITY: &'static str = "input";
}

pub struct Derived;
impl ApplicationFeature<Schema> for Derived {
    type Inputs = ApplicationFeatureInputList<DerivedInput, ApplicationFeatureInputLeaf>;
    const IDENTITY: &'static str = "derived-output-history.derived";
}

pub struct DerivedInput;
impl ApplicationInputPort<Schema, Derived> for DerivedInput {
    type Value = InputView;
    const IDENTITY: &'static str = "derived-input";
    const REQUIRED: bool = false;
}

impl WorthQueryFeatureReadiness<Schema> for Derived {
    fn delivery() -> impl RecordSelection {
        SetRow::COL.id
    }
}

type Pair = WorthQueryRequiredFeaturePair<
    Schema,
    Derived,
    Initial,
    WorthQueryProducerReadiness<Derived, Initial>,
    Preserve,
    WorthQueryProducerReadiness<Derived, Preserve>,
>;
impl ApplicationFeatureDefinition<Schema> for Derived {
    type Outputs = OutputGraph;

    fn declare_members(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        schema.in_feature(Self::IDENTITY, Self::members)
    }

    fn members(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        schema.query::<ReadInputQuery>().query::<ReadSetQuery>()
    }

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<Schema, Self>()
            .required_pair::<Pair>()
            .finish()]
    }
}

pub struct DeriveSet;
impl ApplicationConnectionIdentity for DeriveSet {
    const IDENTITY: &'static str = "derived-output-history.derive-set";
}
impl ApplicationOccurrenceConnectionBinding<Schema, Authored, Derived> for DeriveSet {}
impl WorthQueryApplicationRequiredOutputConnection<Schema> for DeriveSet {
    type Source = SetInputBinding;
    type Demand = Demand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;

    fn demand_from_source(
        input: &SetInput,
    ) -> Result<Demand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(Demand(input.id))
    }
}

pub type OutputGraph = ApplicationDemandOutputGraph<
    ApplicationConnectionRef<Schema, Authored, InputPort, Derived, DerivedInput, DeriveSet>,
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
        let access = branch_access();
        let policy =
            ApplicationPolicyRef::<Schema, Contracts>::from_schema_identifier("BranchAccess");
        let path = ApplicationAuthorizationPathBuilder::from_principal(principal).allow(principal);
        Ok(Derived::declare_members(Authored::declare_members(schema))
            .policy(policy)
            .ability(access)
            .ability_policy(access, policy, [path])
            .declared_operation::<SetInputOp>(
                SetInputOp::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .application_mutation_binding::<SetInputBinding>()
            .declared_operation::<ObserveSetOp>(
                ObserveSetOp::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .application_mutation_binding::<ObserveSetBinding>()
            .declared_operation::<CreateSetOp>(
                CreateSetOp::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .application_mutation_binding::<CreateSetBinding>()
            .declared_operation::<RefreshSetOp>(
                RefreshSetOp::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .application_mutation_binding::<RefreshSetBinding>())
    }
}

pub struct Contribution;
impl ApplicationSchemaContribution<Schema> for Contribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("derived-output-history.contribution");
    type Members = (Records, PrincipalBinding, Contracts);
}
impl WorthQueryApplicationContribution<Schema> for Contribution {
    type Configuration = ();

    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.producer::<Initial>()?;
        contracts.producer::<Preserve>()?;
        contracts.conditional::<WorthQueryProducerReadiness<Derived, Initial>>()?;
        contracts.conditional::<WorthQueryProducerReadiness<Derived, Preserve>>()?;
        Ok(())
    }

    fn configure(
        _: (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<SetInputBinding, _>(SetInputHandler)?;
        setup.handler::<ObserveSetBinding, _>(ObserveSetHandler)?;
        setup.handler::<CreateSetBinding, _>(Provider)?;
        setup.handler::<RefreshSetBinding, _>(Provider)?;
        setup.producer::<Initial>(Provider)?;
        setup.producer::<Preserve>(Provider)?;
        setup.conditional::<WorthQueryProducerReadiness<Derived, Initial>>(())?;
        setup.conditional::<WorthQueryProducerReadiness<Derived, Preserve>>(())
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(schema = Schema, identity = "derived-output-history.program", contributions = (Contribution,),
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
    for id in [super::INPUT, super::factless::UPSTREAM, ADJUSTMENT] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                Input::reference(),
                WorthQueryApplicationEntityKey::new(format!("input-{id}")).unwrap(),
            )
            .field(InputRow::COL.id, id)
            .field(InputRow::COL.value, 0_u64),
        )?;
    }
    Ok(())
}

pub type DirectoryHome = WorthQueryApplicationHome<Schema, Program>;

pub fn open(path: &Path, clock: &WorthQueryAdmissionClock) -> DirectoryHome {
    DirectoryHome::open_directory(path, home_config(clock)).expect("the Directory Home opens")
}

pub fn home_config(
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
