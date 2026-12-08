use std::time::Duration;

use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace, application_schema::fragment::*,
    authentication::*, worth_query_authentication_audience, worth_query_authentication_method,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_principal_issuer,
    worth_query_structured_value_binding, WorthQuery, WorthQueryRecord, WorthQueryRelation,
    WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::{
            WorthQueryAdmissionClock, WorthQueryLocalProcessPrincipal,
        },
        application_installation::ApplicationBuildIdentity,
        primary_graph::*,
        temporal_contribution::{
            WorthQueryRecurringConfig, WorthQueryRecurringGate, WorthQueryRecurringLifecycle,
            WorthQueryRecurringOccurrence, WorthQueryRecurringRule,
        },
        worth_query_application_program, WorthQueryHomeConfig,
    },
    Home, InstallableProgram,
};

const NAMESPACE: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("worth.net.court.schedule");
worth_query_principal_issuer!(Issuer);
worth_query_authentication_audience!(Audience);
worth_query_authentication_method!(Method);

#[derive(WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.net.court",
    name = "schedule",
    members(Contribution)
)]
pub struct Schema;

#[derive(WorthQuerySchema)]
#[worth_query(fragment, bindings = Codecs, members(Rule, Mapping, Operator))]
pub struct Records;
worth_query_native_scalar_bindings!(pub Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(RuleFacts),
    relations(HubRules),
    reference(Schema, Records)
)]
pub struct Rule;
#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MapsTo),
    reference(Schema, Records)
)]
pub struct Mapping;
#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(OperatorFacts), reference(Schema, Records))]
pub struct Operator;
#[derive(WorthQueryRelation)]
#[worth_query(from = Mapping, to = Operator, reference(Schema, Records))]
pub struct MapsTo;
#[derive(WorthQueryRelation)]
#[worth_query(from = Rule, to = Rule, reference(Schema, Records))]
pub struct HubRules;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OperatorFacts, fragment = Records, entity = Operator)]
pub struct OperatorRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = RuleFacts, fragment = Records, entity = Rule)]
pub struct RuleRecord {
    #[worth_query(equality, unique, read_only)]
    pub rule_id: String,
    pub revision: u64,
    pub due_ns: u64,
    pub interval_ns: u64,
    pub max_fires: u64,
    pub fired_count: u64,
    pub lifecycle: WorthQueryRecurringLifecycle,
    #[worth_query(equality)]
    pub gate: WorthQueryRecurringGate,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(NAMESPACE, denial)
});

worth_query_principal_binding! {
    pub Owner in Schema, mapping Mapping => Operator {
        identity: MappingRow::COL.identity,
        status: MappingRow::COL.status,
        target: MapsTo,
        principal: OperatorRow::COL.id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(NAMESPACE, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = Schema, root = Rule, namespace = NAMESPACE, member)]
pub struct RuleView {
    #[worth_query(field = RuleRecord::COL.rule_id)]
    pub rule_id: String,
    #[worth_query(field = RuleRecord::COL.revision)]
    pub revision: u64,
    #[worth_query(field = RuleRecord::COL.due_ns)]
    pub due_ns: u64,
    #[worth_query(field = RuleRecord::COL.interval_ns)]
    pub interval_ns: u64,
    #[worth_query(field = RuleRecord::COL.max_fires)]
    pub max_fires: u64,
    #[worth_query(field = RuleRecord::COL.fired_count)]
    pub fired_count: u64,
    #[worth_query(field = RuleRecord::COL.lifecycle)]
    pub lifecycle: WorthQueryRecurringLifecycle,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Schema, context = Desktop, namespace = NAMESPACE, member,
    result = RuleView, public = true, root = Rule, scope = RuleRecord::COL.rule_id, root_path(HubRules),
    order_by(RuleView::rule_id(), Ascending), limits = 4)]
pub struct ReadRules {
    #[worth_query(scope)]
    pub hub: String,
}

#[derive(WorthQueryRecurringRule)]
#[worth_query(
    schema = Schema, identity = "worth.net.court.recurrence", operation = FireRule,
    context = Desktop, entity = Rule, record = RuleRecord, row = RuleView,
    query = ReadRulesBinding, link = HubRules, hub = "hub", principal_only, bindings = Codecs,
)]
pub struct Recurrence;

worth_query_application_program! {
    pub program Program for Schema {
        identity: "worth.net.court.schedule.program",
        contribution: Contribution {
            identity: "worth.net.court.schedule.contribution",
            members: [Records, Owner],
            conditionals: Config { rule: Recurrence },
        },
        feature: Feature => Definition / Runtime {
            identity: "worth.net.court.schedule.feature",
            query(ReadRulesBinding) { definition: ReadRulesQuery::definition(); };
        }
    }
}

impl InstallableProgram for Program {
    type Schema = Schema;
}

pub fn principal() -> WorthQueryLocalProcessPrincipal {
    let external = WorthQueryExternalPrincipalIdentity::new(Issuer, "owner").unwrap();
    WorthQueryLocalProcessPrincipal::new(external, Audience, Method, Duration::from_secs(60))
        .unwrap()
}

pub fn open(clock: WorthQueryAdmissionClock) -> Home<Program> {
    let authoring = Config {
        feature: Runtime::new(),
        rule: WorthQueryRecurringConfig::new(principal(), clock.clone()),
    };
    let build = ApplicationBuildIdentity::parse("8297ac3f-017e-4de0-a9b2-b8747dfc1698").unwrap();
    let config = WorthQueryHomeConfig::new(build, (authoring,))
        .with_clock(clock)
        .with_initial_state(|_, graph, installed| {
            Recurrence::seed_hub(graph)?;
            graph.bind_principal(
                &installed.principal_binding(Owner::reference()).unwrap(),
                WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
                1_u64,
                principal().identity().clone(),
                WorthQueryPrincipalMappingStatus::Enabled,
            )?;
            Recurrence::seed_rule(
                graph,
                &WorthQueryRecurringOccurrence {
                    rule_id: "work".to_owned(),
                    revision: 1,
                    due_ns: 100_000_000,
                    interval_ns: 100_000_000,
                    max_fires: 2,
                    fired_count: 0,
                },
            )
        });
    Home::open_memory(config).unwrap()
}
