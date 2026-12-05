//! Recurring catch-up and durable progress through the ordinary Session schedule.
use std::{marker::PhantomData, time::Duration};
#[path = "session_schedule_live.rs"]
mod live;
#[path = "session_schedule_refusals.rs"]
mod refusals;
use refusals::{config, TestDirectory};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_query::ApplicationQueryParameterSet,
    application_schema::{fragment::Registration, *},
    authentication::*,
    worth_query_authentication_audience, worth_query_authentication_method,
    worth_query_identity_namespace, worth_query_native_scalar_bindings, worth_query_operation,
    worth_query_operation_reads, worth_query_operation_writes, worth_query_principal_binding,
    worth_query_principal_issuer, WorthQuery, WorthQueryContext, WorthQueryRecord,
    WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::{
            WorthQueryAdmissionClock, WorthQueryAdmissionTimeController,
            WorthQueryLocalProcessPrincipal as LocalPrincipal,
        },
        application_contribution::{
            WorthQueryApplicationConditionalPackageContract as ConditionalContract,
            WorthQueryOutputReadinessContractDenial as ContractDenial, *,
        },
        domain::{
            WorthQueryClockCoordinate, WorthQueryClockSourceIdentity,
            WorthQueryClockTimelineIdentity, WorthQueryInstalledApplicationSchema,
            WorthQueryTemporalIntentBounds,
        },
        primary_graph::{
            WorthQueryTemporalInvocationFailure as InvocationFailure,
            WorthQueryTemporalInvocationFailureKind as FailureKind, *,
        },
        program_transition::worth_query_default_build_id,
        temporal_contribution::{
            WorthQueryRecurringLifecycle as RuleLifecycle,
            WorthQueryRecurringOccurrence as Occurrence, *,
        },
        worth_query_application_program, WorthQueryHomeConfig, DEFAULT_HOST_EXECUTION_POLICY,
    },
    Home, InstallableProgram,
};

const NAMESPACE: ApplicationIdentityNamespace = worth_query_identity_namespace!("court.schedule");
worth_query_principal_issuer!(LocalIssuer);
worth_query_authentication_audience!(LocalAudience);
worth_query_authentication_method!(LocalMethod);

#[derive(WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "court.schedule",
    name = "schedule",
    members(Contribution)
)]
struct Schema;
#[derive(WorthQuerySchema)]
#[worth_query(fragment, name = "schedule_records", bindings = Codecs, members(Rule, Mapping))]
struct Records;
worth_query_native_scalar_bindings!(Codecs);
impl fragment::Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl fragment::Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}
impl fragment::Scalar<RuleLifecycle> for Codecs {
    type Binding = WorthQueryRecurringLifecycleBinding;
}
#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(RuleIdentity, RuleFacts),
    relations(Rules),
    reference(Schema, Records)
)]
struct Rule;
#[derive(WorthQueryRelation)]
#[worth_query(to = Rule, from = Rule, reference(Schema, Records))]
struct Rules;
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = RuleIdentity, fragment = Records, entity = Rule)]
struct RuleIdentityRecord {
    #[worth_query(equality, unique, read_only)]
    id: String,
}
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = RuleFacts, fragment = Records, entity = Rule)]
struct RuleRecord {
    revision: u64,
    due: u64,
    fired: u64,
    lifecycle: RuleLifecycle,
    #[worth_query(equality)]
    gate: bool,
}
#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(MappingFacts), relations(MapsTo))]
struct Mapping;
#[derive(WorthQueryRelation)]
#[worth_query(to = Rule, from = Mapping, reference(Schema, Records))]
struct MapsTo;
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
struct MappingRecord {
    #[worth_query(equality)]
    identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    status: WorthQueryPrincipalMappingStatus,
}
worth_query_principal_binding! {
    Owner in Schema, mapping Mapping => Rule {
        identity: MappingRecord::COL.identity,
        status: MappingRecord::COL.status,
        target: MapsTo,
        principal: RuleIdentityRecord::COL.id,
    }
}
#[derive(WorthQueryContext)]
#[worth_query(schema = Schema, principal_binding = Owner, mapping = Mapping,
    principal = Rule, principal_identity = String, principal_identity_binding = StringApplicationValueBinding,
    idempotency_key = u64, idempotency_identity = "court.schedule.idempotency",
    denial = UnitApplicationValueBinding)]
struct Context;
#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = Schema, root = Rule, namespace = NAMESPACE, member)]
struct RuleRow {
    #[worth_query(field = RuleIdentityRecord::COL.id)]
    id: String,
    #[worth_query(field = RuleRecord::COL.revision)]
    revision: u64,
    #[worth_query(field = RuleRecord::COL.due)]
    due: u64,
    #[worth_query(field = RuleRecord::COL.fired)]
    fired: u64,
    #[worth_query(field = RuleRecord::COL.lifecycle)]
    lifecycle: RuleLifecycle,
}
impl WorthQueryRecurringRow for RuleRow {
    fn occurrence(&self) -> Occurrence {
        Occurrence {
            rule_id: self.id.clone(),
            revision: self.revision,
            due_ns: self.due,
            interval_ns: 10,
            max_fires: 3,
            fired_count: self.fired,
        }
    }

    fn lifecycle(&self) -> RuleLifecycle {
        self.lifecycle
    }
}
#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Schema, context = Context, namespace = NAMESPACE, member,
    result = RuleRow, public = true, root = Rule, scope = RuleIdentityRecord::COL.id, root_path(Rules),
    order_by(RuleRow::id(), Ascending), limits = 4)]
struct ReadRules {
    #[worth_query(scope)]
    hub: String,
}
worth_query_operation!(Fire for Schema, input WorthQueryRecurringOccurrenceBinding);
worth_query_operation_reads!(Fire => [<RuleIdentityRecord as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("id") }>>::Selector, <RuleRecord as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("revision") }>>::Selector, <RuleRecord as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("lifecycle") }>>::Selector]);
worth_query_operation_writes!(Fire => [<RuleRecord as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("revision") }>>::WriteMarker, <RuleRecord as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("lifecycle") }>>::WriteMarker, <RuleRecord as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("fired") }>>::WriteMarker, <RuleRecord as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("due") }>>::WriteMarker]);

struct Recurrence(Option<WorthQueryAdmissionTimeController>);

struct ScheduleFixtureConfig {
    rule: WorthQueryRecurringConfig,
    expires_caller_when_firing: Option<WorthQueryAdmissionTimeController>,
}
type Node = WorthQueryRecurringNode<Recurrence>;
type Clock = WorthQueryRecurringClock<Recurrence>;
type FireEffects = WorthQueryApplicationEffectProgramBuilder<Schema, Fire, Occurrence, Rule>;
impl WorthQueryRecurringRuleIdentity for Recurrence {
    const NODE: &'static str = "scheduled-rule";
    const CLOCK: &'static str = "court.schedule.clock";
    const PROJECTOR: &'static str = "court.schedule.projector";
    const INVOKER: &'static str = "court.schedule.invoker";
    const PRINCIPAL_SOURCE: &'static str = "court.schedule.owner";
}
type SchemaBuilder = ApplicationSchemaDeclarationBuilder<Schema>;
impl Registration<Schema> for Recurrence {
    fn register(
        builder: SchemaBuilder,
    ) -> Result<SchemaBuilder, ApplicationSchemaDeclarationDenial> {
        let op = Fire::reference();
        Ok(builder
            .operation(op.definition().no_external_effect().no_aftermath().finish())
            .operation_projection_work_budget(op, 16)
            .operation_read_field(op, RuleIdentityRecord::COL.id)
            .operation_read_field(op, RuleRecord::COL.revision)
            .operation_read_field(op, RuleRecord::COL.due)
            .operation_read_field(op, RuleRecord::COL.fired)
            .operation_read_field(op, RuleRecord::COL.lifecycle)
            .operation_write(op, RuleRecord::COL.revision)
            .operation_write(op, RuleRecord::COL.due)
            .operation_write(op, RuleRecord::COL.fired)
            .operation_write(op, RuleRecord::COL.lifecycle))
    }
}
impl WorthQueryTemporalOperationInvoker<Schema, Fire, Occurrence, Rule> for Recurrence {
    const SEMANTIC_IDENTITY: &'static str = Recurrence::INVOKER;
    type Projection = WorthQueryInvariantMutationTarget<Schema, Rule>;
    fn project(
        &self,
        input: &Occurrence,
        reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Fire>,
        _: &WorthQueryInvariantEntityIdentity<Schema, Rule>,
    ) -> Result<Self::Projection, InvocationFailure> {
        let kind = FailureKind::ProjectionRejected;
        let refused = || InvocationFailure::new(kind, "Rule projection refused.");
        let rule = reader
            .resolve_entity(RuleIdentityRecord::COL.id, input.rule_id.clone())
            .map_err(|_| refused())?;
        reader
            .decision_field(&rule, RuleRecord::COL.fired)
            .map_err(|_| refused())?;
        reader.mutation_target(&rule).map_err(|_| refused())
    }
    fn next_occurrence_on_schedule(
        &self,
        input: &Occurrence,
        _: &Self::Projection,
        schedule: &WorthQueryTemporalOccurrenceSchedule,
        revision: u64,
    ) -> Result<WorthQueryTemporalOccurrenceOutcome<Occurrence>, InvocationFailure> {
        recurring_next_occurrence_with_schedule(input, schedule, revision)
    }
    fn apply(
        &self,
        input: Occurrence,
        target: Self::Projection,
        effects: &mut FireEffects,
    ) -> Result<(), InvocationFailure> {
        let refused =
            |_| InvocationFailure::new(FailureKind::InvocationRejected, "Cannot update the rule.");
        if input.fired_count == 0
            && let Some(time) = &self.0
        {
            time.advance(Duration::from_secs(3)).unwrap();
        }
        let rule = effects.projected_entity(&target).map_err(refused)?;
        effects
            .write_field(&rule, RuleRecord::COL.fired, input.fired_count + 1)
            .map_err(refused)
    }
}
fn node_spec() -> WorthQueryDesktopTemporalNodeSpec {
    WorthQueryDesktopTemporalNodeSpec::from_fields(
        "fire_scheduled_rule",
        1,
        Recurrence::NODE,
        RuleIdentityRecord::COL.id,
        RuleRecord::COL.gate,
        "court.schedule.temporal",
    )
}
impl WorthQueryApplicationConditionalBinding<Schema> for Recurrence {
    type Configuration = ScheduleFixtureConfig;
    type Installed = WorthQueryInstalledDesktopTemporalClock<Schema, Node, Clock>;
    type Operation = Fire;
    const IDENTITY: &'static str = "court.schedule.recurrence";
    fn package_contract(
        declaration: &ErasedApplicationSchemaDeclaration,
    ) -> Result<ConditionalContract, ContractDenial> {
        node_spec().package_contract(declaration, Fire::reference(), Node::reference().unwrap())
    }
    fn install(
        config: Self::Configuration,
        _: &WorthQueryApplicationConditionalProducerAccess<'_, Schema>,
        installation: &mut WorthQueryConditionalApplicationRuntimeInstallation<Schema>,
    ) -> Result<Self::Installed, WorthQueryConditionalRuntimeInstallationDenial> {
        let declaration = Schema::declaration().unwrap();
        let binding = node_spec()
            .conditional_binding(declaration.erased(), Fire::reference())
            .unwrap();
        let (clock_source, _) = WorthQueryDesktopClockSource::new(
            WorthQueryClockSourceIdentity::declare("court.schedule.source").unwrap(),
            WorthQueryClockTimelineIdentity::declare("court.schedule.timeline").unwrap(),
            WorthQueryClockCoordinate::from_nanoseconds(0),
        );
        let principal_source = config
            .rule
            .admit_owner::<Schema, Self>(installation.installed_schema())
            .unwrap();
        install_desktop_temporal_clock_operation(
            installation,
            WorthQueryDesktopTemporalBindingSpec {
                operation: Fire::reference(),
                conditional_binding: binding,
                node: Node::reference().unwrap(),
                predicate: WorthQueryAlwaysReadyTemporalPredicate,
                clock_source,
                parameters: ApplicationQueryParameterSet::new(),
                projector: WorthQueryRecurringProjector::<Self>::default(),
                bounds: WorthQueryTemporalIntentBounds::new(4, 16, 1).unwrap(),
                principal_binding: Owner::reference(),
                principal_source,
                scope_field: RuleIdentityRecord::COL.id,
                scope_value: "hub".to_owned(),
                invoker: Recurrence(config.expires_caller_when_firing),
                identity_field: RuleIdentityRecord::COL.id,
                revision_field: RuleRecord::COL.revision,
                lifecycle_field: RuleRecord::COL.lifecycle,
                active_lifecycle: RuleLifecycle::Active,
                completed_lifecycle: RuleLifecycle::Completed,
                due_field: WorthQueryTemporalDueField::new(RuleRecord::COL.due),
                authorization: WorthQueryPublicTemporalOperationAuthorization,
                query_authorization: WorthQueryPublicTemporalQueryAuthorization,
                _marker: PhantomData::<fn() -> (Clock, ReadRulesBinding, Rule, Rule)>,
            },
        )
        .map_err(|denial| recurring_installation_denial("install scheduled rule", denial))
    }
}
fixture_owner_authorization!(FireAuthorization for Schema in Records, Rule; Fire);
worth_query_application_program! {
    program Program for Schema {
        identity: "court.schedule.program",
        contribution: Contribution {
            identity: "court.schedule.contribution",
            members: [Records, Owner, FireAuthorization],
            conditionals: Config { recurrence: Recurrence },
        },
        feature: Feature => Definition / Runtime {
            identity: "court.schedule.feature",
            query(ReadRulesBinding) { definition: ReadRulesQuery::definition(); };
            query(live::WatchRulesBinding) { definition: live::WatchRulesQuery::definition(); };
        }
    }
}
#[path = "session_schedule_fork.rs"]
mod fork;
#[path = "session_schedule_merge.rs"]
mod merge;

fn owner() -> LocalPrincipal {
    let identity = WorthQueryExternalPrincipalIdentity::new(LocalIssuer, "owner").unwrap();
    let lifetime = Duration::from_secs(60);
    LocalPrincipal::new(identity, LocalAudience, LocalMethod, lifetime).unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let hub = WorthQueryApplicationEntityKey::new("hub").unwrap();
    let rule = || WorthQueryApplicationEntityKey::new("rule").unwrap();
    graph.bind_principal(
        &schema.principal_binding(Owner::reference()).unwrap(),
        WorthQueryApplicationPrincipalKey::new("hub").unwrap(),
        "hub".to_owned(),
        owner().identity().clone(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    let seed = WorthQueryApplicationEntitySeed::new(Rule::reference(), rule())
        .field(RuleIdentityRecord::COL.id, "rule".to_owned())
        .field(RuleRecord::COL.revision, 1)
        .field(RuleRecord::COL.due, 10)
        .field(RuleRecord::COL.fired, 0)
        .field(RuleRecord::COL.lifecycle, RuleLifecycle::Active)
        .field(RuleRecord::COL.gate, true);
    graph.bind_entity(seed)?;
    let link = WorthQueryApplicationRelationSeed::new(Rules::reference(), "link", hub, rule());
    graph.bind_relation(link)
}

#[path = "session_schedule_progress.rs"]
mod progress;
