//! A principal may publish observations for the sources it owns.
use std::{num::NonZeroUsize, path::Path, time::Duration};

use super::reading::{SourceStatus, SourceStatusRead};
use super::related_scope::{RelatedSourceStatus, RelatedSourceStatusRead};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_program::*,
    application_schema::{fragment::*, observed::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_policy, worth_query_principal_binding, worth_query_structured_value_binding,
    WorthQueryAbilities, WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_contribution::*,
    application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*,
    worth_query_application_program, WorthQueryHomeConfig,
};
use worth_query_host::InstallableProgram;

const NAMESPACE: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("observed.court.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.observed.court",
    name = "observed_court",
    members(ObservedContribution)
)]
pub struct Schema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, name = "observed_court", bindings = Codecs, members(Actor, Mapping, Source))]
pub struct Records;

worth_query_native_scalar_bindings!(pub Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ActorFacts),
    relations(OwnsSource),
    reference(Schema, Records)
)]
pub struct Actor;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingActor),
    reference(Schema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(SourceFacts),
    relations(StatusAuthority),
    reference(Schema, Records)
)]
pub struct Source;

#[derive(WorthQueryRelation)]
#[worth_query(from = Mapping, to = Actor, reference(Schema, Records))]
pub struct MappingActor;

#[derive(WorthQueryRelation)]
#[worth_query(from = Actor, to = Source, reference(Schema, Records))]
pub struct OwnsSource;

#[derive(WorthQueryRelation)]
#[worth_query(from = Source, to = Source, reference(Schema, Records))]
pub struct StatusAuthority;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ActorFacts, fragment = Records, entity = Actor)]
pub struct ActorRow {
    #[worth_query(equality, read_only)]
    pub actor_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub mapping_status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = SourceFacts, fragment = Records, entity = Source)]
pub struct SourceRow {
    #[worth_query(equality, unique, read_only)]
    pub source_id: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(NAMESPACE, denial)
});

worth_query_principal_binding! {
    pub ActorBinding in Schema, mapping Mapping => Actor {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingActor,
        principal: ActorRow::COL.actor_id,
    }
    context pub Local {
        idempotency: u64 = worth_query_identity!(NAMESPACE, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthQueryAbilities)]
#[worth_query(schema = Schema, scoped_to = Source)]
pub enum SourceAbility {
    Publish,
}

worth_query_policy!(pub SourceAccess in Schema);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sample {
    pub pending: u64,
}

pub struct Status<const LIMIT: usize>;

impl<const LIMIT: usize> WorthObservedChannel<Schema> for Status<LIMIT> {
    type Key = u64;
    type Value = Sample;
    type KeyField = <SourceRow as RecordColumnMember<{ column_member("source_id") }>>::Selector;
    type Context = Local;
    type PublishAbility = source_ability::Publish;

    const WIRE_ID: &'static str = if LIMIT == 1 {
        "single_status"
    } else {
        "source_status"
    };
    const MAX_ENTRIES: NonZeroUsize = NonZeroUsize::new(LIMIT).unwrap();
    const STALE_AFTER: Duration = Duration::from_secs(15);
    const CAPACITY_POLICY: ObservedCapacityPolicy = ObservedCapacityPolicy::RejectNew;
    const COALESCE: ObservedCoalesce = ObservedCoalesce::LatestPerKey;

    fn context() -> Local {
        Local
    }

    fn key_field() -> Self::KeyField {
        SourceRow::COL.source_id
    }

    fn publish_ability() -> ApplicationAbilityRef<Schema, Self::PublishAbility, Source> {
        source_ability::Publish::reference()
    }
}

pub struct Feature;
impl ApplicationFeature<Schema> for Feature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "observed.court.feature.v1";
}

pub struct Definition;
impl ApplicationFeatureDefinition<Schema> for Definition {
    type Outputs = ApplicationNoOutputGraph;
    fn members(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        let reaches_source =
            ApplicationAuthorizationPathBuilder::from_principal(Actor::reference())
                .forward(OwnsSource::reference())
                .allow(Source::reference());
        schema.policy(SourceAccess::reference()).ability_rule(
            source_ability::Publish::reference(),
            SourceAccess::reference(),
            ApplicationAuthorizationRule::<Schema, Actor, Source>::new().path(reaches_source),
        )
    }
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<Schema, Feature>().finish()]
    }
}
impl Registration<Schema> for Definition {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(<Self as ApplicationFeatureDefinition<Schema>>::declare_members(builder))
    }
}
impl WorthQueryFeatureDefinition<Schema> for Definition {
    type Configuration = ();
    fn contracts(
        _: &mut WorthQueryApplicationContributionContracts<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        Ok(())
    }
    fn configure(
        _: (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.observed_channel::<Status<1>>()?;
        setup.observed_channel::<Status<1000>>()?;
        setup.reading(SourceStatusRead::reference(), SourceStatus)?;
        setup.reading(RelatedSourceStatusRead::reference(), RelatedSourceStatus)
    }
}

worth_query_application_program! {
    pub program ObservedProgram for Schema {
        identity: "observed.court.program.v1",
        rules: ApplicationRuleLeaf,
        contribution: ObservedContribution {
            identity: "observed.court.contribution.v1",
            members: [Records, ActorBinding, SourceStatusRead, RelatedSourceStatusRead],
        },
        feature_definition: Definition,
    }
}

impl InstallableProgram for ObservedProgram {
    type Schema = Schema;
}

worth_query_decl::facade::worth_query_authentication_method!(ObservedMethod);
worth_query_decl::facade::worth_query_authentication_audience!(ObservedAudience);
worth_query_decl::facade::worth_query_principal_issuer!(ObservedIssuer);

pub type Home = worth_query_host::Home<ObservedProgram>;

fn key<E>(label: &str) -> WorthQueryApplicationEntityKey<Schema, E> {
    WorthQueryApplicationEntityKey::new(label).unwrap()
}

fn identity(name: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(ObservedIssuer, name).unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    installed: &WorthQueryInstalledApplicationSchema<Schema>,
    count: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(ActorBinding::reference())
        .unwrap();
    for (name, id) in [("first", 1), ("second", 2)] {
        graph.bind_principal(
            &binding,
            WorthQueryApplicationPrincipalKey::new(name).unwrap(),
            id,
            identity(name),
            WorthQueryPrincipalMappingStatus::Enabled,
        )?;
    }
    for number in 0..=count {
        let label = format!("source-{number}");
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Source::reference(), key(&label))
                .field(SourceRow::COL.source_id, number),
        )?;
        let actor = if number < count { "first" } else { "second" };
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            OwnsSource::reference(),
            label.as_str(),
            key(actor),
            key(&label),
        ))?;
    }
    if count > 0 {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            StatusAuthority::reference(),
            "status-authority",
            key(&format!("source-{count}")),
            key("source-0"),
        ))?;
    }
    Ok(())
}

pub fn open(path: Option<&Path>, clock: &WorthQueryAdmissionClock, count: u64) -> Home {
    let build = ApplicationBuildIdentity::parse("64eb98d7-6e47-43d0-83a6-0e7fa71c0cad").unwrap();
    let config = WorthQueryHomeConfig::new(build, ((),))
        .with_clock(clock.clone())
        .with_initial_state(move |_, graph, installed| seed(graph, installed, count));
    match path {
        Some(path) => Home::open_directory(path, config),
        None => Home::open_memory(config),
    }
    .unwrap_or_else(|cause| panic!("observation Home opens: {cause:?}"))
}

pub fn session<'home>(
    home: &'home Home,
    clock: &WorthQueryAdmissionClock,
    name: &str,
) -> worth_query_host::Session<'home, ObservedProgram> {
    let principal = WorthQueryLocalProcessPrincipal::new(
        identity(name),
        ObservedAudience,
        ObservedMethod,
        Duration::from_secs(600),
    )
    .unwrap();
    home.local_session(principal, clock).unwrap()
}
