//! The stockroom program: one edit, one rule, and how each column merges.
use std::path::Path;
use std::time::Duration;

use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::authentication::*;
use worth_query_decl::facade::{worth_query_ability, worth_query_policy};
use worth_query_host::facade::branches::{
    BranchAuthorization, ComparatorVerdict, ComparedValues, ConcurrentRule, CustomPolicyIdentity,
    CustomPolicyLaws, MergePolicies, SetDiscipline,
};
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

use super::handler::StockEditor;
use super::invariant::{self, NonNegativeStock};
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(StockMethod);
worth_query_decl::facade::worth_query_authentication_audience!(StockAudience);
worth_query_decl::facade::worth_query_principal_issuer!(StockIssuer);

worth_query_ability!(pub GovernBranches scoped_to Owner, in StockSchema);
worth_query_policy!(pub GovernancePolicy in StockSchema);

/// The owner governs the Home's branches.
pub struct Governance;
impl Registration<StockSchema> for Governance {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<StockSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<StockSchema>, ApplicationSchemaDeclarationDenial>
    {
        let path = ApplicationAuthorizationPathBuilder::from_principal(Owner::reference())
            .where_equal(
                OwnerFacts::owner_id(),
                ApplicationEncodedScalarValue::try_new(OWNER).expect("an owner id encodes"),
            )
            .expect("the owner id is an equality column");
        Ok(builder
            .policy(GovernancePolicy::reference())
            .ability(GovernBranches::reference())
            .ability_policy(
                GovernBranches::reference(),
                GovernancePolicy::reference(),
                [path.allow(Owner::reference())],
            ))
    }
}

pub struct StockFeature;
impl ApplicationFeature<StockSchema> for StockFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "branch-merge.dx.feature.v1";
}

worth_query_application_program! {
    pub feature StockActions<StockSchema> for StockFeature => StockRuntime {
        query(ReadItemBinding) { definition: ReadItemQuery::definition(); };
        query(ReadLabelsBinding) { definition: ReadLabelsQuery::definition(); };
        query(ReadRestrictionsBinding) { definition: ReadRestrictionsQuery::definition(); };
        query(ReadPinsBinding) { definition: ReadPinsQuery::definition(); };
        action edit(EditStockBinding, StockEdited, StockEditor) as EditStockAction {};
    }
}

/// The actions' feature plus the rule.
pub struct StockDefinition;
type Actions = StockActions;

impl ApplicationFeatureDefinition<StockSchema> for StockDefinition {
    type Outputs = <Actions as ApplicationFeatureDefinition<StockSchema>>::Outputs;
    fn members(
        schema: ApplicationSchemaDeclarationBuilder<StockSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<StockSchema> {
        let schema = <Actions as ApplicationFeatureDefinition<StockSchema>>::members(schema);
        invariant::declare(schema)
            .operation_initialize_relation_field(EditStockOp::reference(), pin_weight())
    }
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        <Actions as ApplicationFeatureDefinition<StockSchema>>::feature_specs()
    }
}

impl Registration<StockSchema> for StockDefinition {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<StockSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<StockSchema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(<Self as ApplicationFeatureDefinition<StockSchema>>::declare_members(builder))
    }
}

impl WorthQueryFeatureDefinition<StockSchema> for StockDefinition {
    type Configuration = StockRuntime;
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<StockSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        <Actions as WorthQueryFeatureDefinition<StockSchema>>::contracts(contracts)
    }
    fn configure(
        runtime: StockRuntime,
        setup: &mut WorthQueryApplicationContributionSetup<'_, StockSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        <Actions as WorthQueryFeatureDefinition<StockSchema>>::configure(runtime, setup)?;
        invariant::install(setup)
    }
}

worth_query_application_program! {
    pub program StockProgram for StockSchema {
        identity: "branch-merge.dx.program.v1",
        rules: ApplicationRuleList<
            ApplicationRuleAt<
                ApplicationLocalRuleRef<StockSchema, StockFeature, NonNegativeStock>,
                ApplicationCommitBoundary,
            >,
            ApplicationRuleLeaf,
        >,
        contribution: StockContribution {
            identity: "branch-merge.dx.contribution.v1",
            members: [Records, OwnerBinding, Governance],
        },
        feature_definition: StockDefinition,
    }
}

pub type StockHome = WorthQueryApplicationHome<StockSchema, StockProgram>;

impl worth_query_host::InstallableProgram for StockProgram {
    type Schema = StockSchema;

    fn branch_authorization() -> Option<BranchAuthorization<StockSchema>> {
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .deleting(governs())
                .merging(governs())
                .administering(governs()),
        )
    }

    fn merge_policies() -> MergePolicies<StockSchema> {
        MergePolicies::new()
            .monotonic_counter(ItemFacts::on_hand())
            .custom(
                ItemFacts::notes(),
                CustomPolicyIdentity {
                    name: "longer-notes",
                    version: 1,
                },
                CustomPolicyLaws::Symmetric,
                longer,
            )
            .additive_set(
                Labelled::reference(),
                SetDiscipline::TombstonedDelta(ConcurrentRule::Conflict),
            )
            .additive_set(Restricted::reference(), SetDiscipline::UnionOnly)
    }
}

/// The longer text wins; two of one length conflict.
fn longer(values: ComparedValues<'_>) -> ComparatorVerdict {
    let length = |value| match value {
        Some(&worth_foundational::facade::AspectValue::String(ref text)) => {
            text.canonical_text().len()
        }
        _ => 0,
    };
    match length(values.target).cmp(&length(values.source)) {
        std::cmp::Ordering::Greater => ComparatorVerdict::Target,
        std::cmp::Ordering::Less => ComparatorVerdict::Source,
        std::cmp::Ordering::Equal => ComparatorVerdict::Conflict,
    }
}

fn governs() -> WorthQueryEligibilityQuestion<StockSchema, Desktop, GovernBranches, OwnerId> {
    WorthQueryEligibilityQuestion::new(
        Desktop,
        GovernBranches::reference(),
        OwnerFacts::owner_id(),
        OWNER,
    )
}

pub const OWNER: u64 = 1;
/// Labels every branch starts with.
pub const LABELS: [&str; 3] = ["fragile", "cold", "heavy"];
/// Items every branch starts with, each with a hundred on hand.
pub const ITEMS: [&str; 2] = ["bolt", "nut"];

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(StockIssuer, "owner").unwrap()
}

fn key<Entity>(value: &str) -> WorthQueryApplicationEntityKey<StockSchema, Entity> {
    WorthQueryApplicationEntityKey::new(value.to_owned()).unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<StockSchema>,
    installed: &WorthQueryInstalledApplicationSchema<StockSchema>,
    unrelated: usize,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(OwnerBinding::reference())
        .unwrap();
    graph.bind_principal(
        &binding,
        WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
        OWNER,
        identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for label in LABELS {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Label::reference(), key(label))
                .field(LabelFacts::label_text(), label.to_owned()),
        )?;
    }
    let untouched = (0..unrelated).map(|item| format!("untouched-{item}"));
    for item in ITEMS.map(str::to_owned).into_iter().chain(untouched) {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Item::reference(), key(&item))
                .field(ItemFacts::sku(), item.clone())
                .field(ItemFacts::barcode(), item.clone())
                .field(ItemFacts::title(), item.clone())
                .field(ItemFacts::shelf(), "A1".to_owned())
                .field(ItemFacts::on_hand(), 100)
                .field(ItemFacts::notes(), String::new()),
        )?;
    }
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        Labelled::reference(),
        "bolt-heavy",
        key("bolt"),
        key("heavy"),
    ))
}

fn config(
    clock: &WorthQueryAdmissionClock,
    unrelated: usize,
) -> WorthQueryHomeConfig<'static, StockSchema, StockProgram> {
    let build = ApplicationBuildIdentity::parse("4a4a4a4a-4a4a-4a4a-8a4a-4a4a4a4a4a4a").unwrap();
    WorthQueryHomeConfig::new(build, (StockRuntime::new(StockEditor),))
        .with_clock(clock.clone())
        .with_initial_state(move |_, graph, installed| seed(graph, installed, unrelated))
}

/// Open the Home at `path`, or in memory, with `unrelated` further items.
pub fn open(path: Option<&Path>, clock: &WorthQueryAdmissionClock, unrelated: usize) -> StockHome {
    let config = config(clock, unrelated);
    match path {
        None => WorthQueryApplicationHome::open_memory(config),
        Some(path) => WorthQueryApplicationHome::open_directory(path, config),
    }
    .unwrap_or_else(|denial| panic!("stock Home opens: {denial}"))
}

pub fn owner(
    home: &StockHome,
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryAuthenticatedExternalPrincipal<StockSchema> {
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    WorthQueryLocalProcessPrincipal::new(
        identity(),
        StockAudience,
        StockMethod,
        Duration::from_secs(600),
    )
    .unwrap()
    .admit(home.primary_graph().installed_schema(), clock.clone())
    .expect("local principal admits")
    .authenticate_local(&scope)
    .expect("local principal authenticates")
}
