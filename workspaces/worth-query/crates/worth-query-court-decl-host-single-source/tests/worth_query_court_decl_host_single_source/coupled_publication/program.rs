use std::{path::Path, time::Duration};

use super::{authored::*, producer::*, schema::*};
use worth_query_decl::facade::{
    application_program::*,
    application_schema::{fragment::*, *},
    authentication::*,
    WorthQueryFeature, WorthQueryProgram,
};
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_contribution::*,
    application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*, WorthQueryHomeConfig,
};

use worth_query_host::Home;

worth_query_decl::facade::worth_query_authentication_method!(Method);
worth_query_decl::facade::worth_query_authentication_audience!(Audience);
worth_query_decl::facade::worth_query_principal_issuer!(Issuer);

pub struct Scope;
impl ApplicationLocalityScope for Scope {
    const IDENTITY: &'static str = "coupled-publication.scope";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Root;
}
pub struct Change;
impl ApplicationChangeShape for Change {
    const IDENTITY: &'static str = "coupled-publication.change";
    const POSTURE: ApplicationChangePosture = ApplicationChangePosture::Reconstruct;
}

#[derive(WorthQueryFeature)]
#[worth_query(schema = Schema, identity = "coupled-publication.entry",
    provides(AuthoredInput), actions((PutInputBinding, InputStored)), locality_and_change = (Scope, Change))]
pub struct Entry;

macro_rules! pair {
    ($feature:ident, $pair:ident, $name:literal, $input:ident, $initial:ident, $preserve:ident, $field:expr) => {
        pub struct $feature;
        impl ApplicationFeature<Schema> for $feature {
            type Inputs = ApplicationFeatureInputList<$input, ApplicationFeatureInputLeaf>;
            const IDENTITY: &'static str = $name;
        }
        impl WorthQueryFeatureReadiness<Schema> for $feature {
            fn delivery() -> impl RecordSelection {
                $field
            }
        }
        pub type $pair = WorthQueryRequiredFeaturePair<
            Schema,
            $feature,
            $initial,
            WorthQueryProducerReadiness<$feature, $initial>,
            $preserve,
            WorthQueryProducerReadiness<$feature, $preserve>,
        >;
    };
}
pair!(
    FirstFeature,
    FirstPair,
    "coupled-publication.first-feature",
    FirstInput,
    InitialFirst,
    PreserveFirst,
    FirstRow::COL.value
);
pair!(
    SecondFeature,
    SecondPair,
    "coupled-publication.second-feature",
    SecondInput,
    InitialSecond,
    PreserveSecond,
    SecondRow::COL.value
);

impl ApplicationFeatureDefinition<Schema> for FirstFeature {
    type Outputs = OutputTree;

    fn members(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        schema
    }

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<Schema, Self>()
            .provides::<FirstOutput>()
            .required_pair::<FirstPair>()
            .finish()]
    }
}
impl ApplicationFeatureDefinition<Schema> for SecondFeature {
    type Outputs = ApplicationNoOutputGraph;

    fn members(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        schema
    }

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<Schema, Self>()
            .required_pair::<SecondPair>()
            .finish()]
    }
}

macro_rules! ports {
    ($output:ident, $provides:ident, $input:ident, $consumes:ident, $value:ident, $name:literal) => {
        pub struct $output;
        impl ApplicationOutputPort<Schema, $provides> for $output {
            type Value = $value;
            const IDENTITY: &'static str = concat!($name, ".output");
        }
        pub struct $input;
        impl ApplicationInputPort<Schema, $consumes> for $input {
            type Value = $value;
            const IDENTITY: &'static str = concat!($name, ".input");
            const REQUIRED: bool = false;
        }
    };
}
ports!(
    AuthoredInput,
    Entry,
    FirstInput,
    FirstFeature,
    OwnerView,
    "coupled-publication.source"
);
ports!(
    FirstOutput,
    FirstFeature,
    SecondInput,
    SecondFeature,
    OwnerView,
    "coupled-publication.first"
);

pub struct RequireFirst;
impl ApplicationConnectionIdentity for RequireFirst {
    const IDENTITY: &'static str = "coupled-publication.require-first";
}
impl ApplicationOccurrenceConnectionBinding<Schema, Entry, FirstFeature> for RequireFirst {}
impl WorthQueryApplicationRequiredOutputConnection<Schema> for RequireFirst {
    type Source = PutInputBinding;
    type Demand = FirstDemand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn demand_from_source(
        input: &PutInput,
    ) -> Result<FirstDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(FirstDemand(input.owner))
    }
}
impl WorthQueryApplicationRequiredOutputSource<Schema, RequireFirst> for PutInputBinding {
    fn demand_from_source(
        input: &PutInput,
    ) -> Result<FirstDemand, WorthQueryRequiredOutputConnectionDenial> {
        <RequireFirst as WorthQueryApplicationRequiredOutputConnection<Schema>>::demand_from_source(
            input,
        )
    }
}

pub struct RequireSecond;
impl ApplicationConnectionIdentity for RequireSecond {
    const IDENTITY: &'static str = "coupled-publication.require-second";
}
impl ApplicationOccurrenceConnectionBinding<Schema, FirstFeature, SecondFeature> for RequireSecond {}
impl WorthQueryApplicationDependentOutputConnection<Schema> for RequireSecond {
    type RootDemand = FirstDemand;
    type Demand = SecondDemand;
    type Discovery = ReadOwner;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn discovery_from_root(
        demand: &FirstDemand,
    ) -> Result<ReadOwner, WorthQueryRequiredOutputConnectionDenial> {
        Ok(ReadOwner { owner: demand.0 })
    }
    fn demands_from_discovery(
        row: &OwnerView,
    ) -> Result<Vec<SecondDemand>, WorthQueryRequiredOutputConnectionDenial> {
        Ok(vec![SecondDemand(row.owner)])
    }
}

pub type OutputTree = ApplicationOutputGraph<
    ApplicationConnectionRef<Schema, Entry, AuthoredInput, FirstFeature, FirstInput, RequireFirst>,
    ApplicationOutputEdge<
        ApplicationConnectionRef<
            Schema,
            FirstFeature,
            FirstOutput,
            SecondFeature,
            SecondInput,
            RequireSecond,
        >,
        ApplicationOutputLeaf,
    >,
>;

pub struct Operations;
impl Registration<Schema> for Operations {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        fn definition<Op, Input>(
            op: ApplicationOperationRef<Schema, Op, Input>,
        ) -> ApplicationOperationDefinition<Schema, Op, Input> {
            op.definition().no_external_effect().no_aftermath().finish()
        }
        Ok(Entry::declare_members(schema)
            .declared_operation::<PutInputOp>(definition(PutInputOp::reference()))
            .application_mutation_binding::<PutInputBinding>()
            .declared_operation::<CreateFirstOp>(definition(CreateFirstOp::reference()))
            .application_mutation_binding::<CreateFirstBinding>()
            .declared_operation::<UpdateFirstOp>(definition(UpdateFirstOp::reference()))
            .application_mutation_binding::<UpdateFirstBinding>()
            .declared_operation::<CreateSecondOp>(definition(CreateSecondOp::reference()))
            .application_mutation_binding::<CreateSecondBinding>()
            .declared_operation::<UpdateSecondOp>(definition(UpdateSecondOp::reference()))
            .application_mutation_binding::<UpdateSecondBinding>()
            .query::<ReadOwnerQuery>()
            .query::<ReadInputQuery>()
            .query::<ReadFirstQuery>()
            .query::<ReadSecondQuery>())
    }
}

pub struct Contribution;
impl ApplicationSchemaContribution<Schema> for Contribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("coupled-publication.contribution");
    type Members = (Records, LocalGroup, Operations);
}
impl WorthQueryApplicationContribution<Schema> for Contribution {
    type Configuration = ();
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.feature::<FirstPair>()?;
        contracts.feature::<SecondPair>()?;
        Ok(())
    }
    fn configure(
        _: (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<PutInputBinding, _>(Put)?;
        setup.feature::<FirstPair>(WorthQueryFeatureRuntime::new(
            WorthQueryFeatureRoleRuntime::new(Derive, Derive, ()),
            WorthQueryFeatureRoleRuntime::new(Derive, Derive, ()),
        ))?;
        setup.feature::<SecondPair>(WorthQueryFeatureRuntime::new(
            WorthQueryFeatureRoleRuntime::new(Derive, Derive, ()),
            WorthQueryFeatureRoleRuntime::new(Derive, Derive, ()),
        ))
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = Schema, identity = "coupled-publication.program", contributions = (Contribution,),
    features = (Entry, FirstFeature, SecondFeature), rules = ApplicationRuleLeaf,
)]
pub struct Program;
impl worth_query_host::InstallableProgram for Program {
    type Schema = Schema;
}

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(Issuer, "group").unwrap()
}

pub fn principal() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(identity(), Audience, Method, Duration::from_secs(600))
        .unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    installed: &WorthQueryInstalledApplicationSchema<Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &installed
            .principal_binding(LocalGroup::reference())
            .unwrap(),
        WorthQueryApplicationPrincipalKey::new("group").unwrap(),
        1_u64,
        identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for (id, key) in [(1_u64, "a"), (2, "b")] {
        let owner = || WorthQueryApplicationEntityKey::new(format!("owner-{id}")).unwrap();
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Owner::reference(), owner())
                .field(OwnerRow::COL.id, id)
                .field(OwnerRow::COL.key, key.to_owned())
                .field(OwnerRow::COL.edit, 0_u64),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            OwnerGroup::reference(),
            format!("owner-group-{id}"),
            owner(),
            WorthQueryApplicationEntityKey::new("group").unwrap(),
        ))?;
    }
    Ok(())
}

pub fn open(path: &Path, clock: &WorthQueryAdmissionClock) -> Home<Program> {
    let build = ApplicationBuildIdentity::parse("e25ea61c-baaf-4856-8455-4999d7bd2ace").unwrap();
    let config = WorthQueryHomeConfig::new(build, ((),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    Home::<Program>::open_directory(path, config)
        .unwrap_or_else(|denial| panic!("Directory opens: {denial:?}"))
}
