use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_program::{
        ApplicationFeature, ApplicationFeatureInputLeaf, ApplicationFeatureSpec,
        ApplicationNoOutputGraph, ApplicationProgramDefinition, ApplicationProgramIdentity,
        ApplicationProgramOutputs, ApplicationRuleLeaf,
    },
    application_schema::fragment::Scalar,
    authentication::{
        WorthQueryExternalPrincipalIdentity, WorthQueryExternalPrincipalIdentityBinding,
        WorthQueryPrincipalMappingStatus, WorthQueryPrincipalMappingStatusBinding,
    },
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_principal_issuer,
    worth_query_structured_value_binding, WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::{
    facade::{
        application_installation::ApplicationBuildIdentity,
        primary_graph::{WorthQueryApplicationPrincipalKey, WorthQueryOperationBodyDenial},
        WorthQueryHomeOpenDisposition, DEFAULT_HOST_EXECUTION_POLICY,
    },
    Home, HomeConfig, InstallableProgram,
};

#[derive(WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "query.consumer-profile",
    members(Catalog, CatalogPrincipal)
)]
pub struct Schema;

#[derive(WorthQuerySchema)]
#[worth_query(fragment, bindings = Codecs, members(Item, ActorMapping))]
pub struct Catalog;
worth_query_native_scalar_bindings!(pub Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(MappingFacts), relations(ActorTarget))]
pub struct ActorMapping;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Catalog, entity = ActorMapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub actor: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRelation)]
#[worth_query(from = ActorMapping, to = Item, reference(Schema, Catalog))]
pub struct ActorTarget;

worth_query_principal_issuer!(Issuer);
const NAMESPACE: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("query.consumer-profile");
worth_query_structured_value_binding!(pub Refusal for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(NAMESPACE, denial)
});
worth_query_principal_binding! {
    pub CatalogPrincipal in Schema, mapping ActorMapping => Item {
        identity: MappingRow::COL.actor,
        status: MappingRow::COL.status,
        target: ActorTarget,
        principal: ItemRow::COL.code,
    }
    context pub CatalogContext {
        idempotency: u64 = worth_query_identity!(NAMESPACE, idempotency),
        denial: Refusal,
    }
}

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(ItemFacts), reference(Schema, Catalog))]
pub struct Item;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ItemFacts, fragment = Catalog, entity = Item)]
pub struct ItemRow {
    #[worth_query(equality, unique, read_only)]
    pub code: u64,
}

struct Feature;

impl ApplicationFeature<Schema> for Feature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "query.consumer-profile.feature";
}

struct Program;

impl ApplicationProgramDefinition<Schema> for Program {
    type Contributions = ();
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("query.consumer-profile");

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<Schema, Feature>().finish()]
    }
}

impl InstallableProgram for Program {
    type Schema = Schema;
}

#[test]
fn directory_home_creates_and_readmits_through_the_consumer_facades() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("consumer.worth");
    let build = ApplicationBuildIdentity::parse("33b07496-68de-4ec6-a200-e17eb032c31d").unwrap();
    let config = HomeConfig::desktop_default(build).with_initial_state(|_, graph, installed| {
        graph.bind_principal(
            &installed
                .principal_binding(CatalogPrincipal::reference())
                .unwrap(),
            WorthQueryApplicationPrincipalKey::new("first-actor").unwrap(),
            7,
            WorthQueryExternalPrincipalIdentity::new(Issuer, "first-actor").unwrap(),
            WorthQueryPrincipalMappingStatus::Enabled,
        )
    });
    let home = Home::<Program>::open_directory(&path, config)
        .expect("open a new Directory Home through the Host facade");
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Created
    );
    assert!(home
        .storage()
        .blobs()
        .expect("admit blob storage")
        .is_some());
    home.close_with(DEFAULT_HOST_EXECUTION_POLICY)
        .expect("close the original Home");

    let config = HomeConfig::desktop_default(build).with_initial_state(|_, _, _| {
        panic!("reopening a Directory Home must not invoke its initializer")
    });
    let home = Home::<Program>::open_directory(&path, config).expect("readmit the closed Home");
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    assert!(home
        .storage()
        .blobs()
        .expect("readmit blob storage")
        .is_some());
    home.retire(DEFAULT_HOST_EXECUTION_POLICY)
        .expect("retire the Home");
}
