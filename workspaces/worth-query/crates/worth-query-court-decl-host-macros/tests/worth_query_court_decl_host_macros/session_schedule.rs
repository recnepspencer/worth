//! Recurring catch-up and durable progress through the ordinary Session schedule.
use std::{marker::PhantomData, path::Path, time::Duration};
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
            WorthQueryAdmissionClock, WorthQueryLocalProcessPrincipal as LocalPrincipal,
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
        identity: MappingFacts::identity(),
        status: MappingFacts::status(),
        target: MapsTo,
        principal: Id = RuleIdentity::id(),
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
    #[worth_query(field = Id)]
    id: String,
    #[worth_query(field = Revision)]
    revision: u64,
    #[worth_query(field = Due)]
    due: u64,
    #[worth_query(field = Fired)]
    fired: u64,
    #[worth_query(field = Lifecycle)]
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
    result = RuleRow, root = Rule, scope = Id, root_path(Rules),
    order_by(RuleRow::id(), Ascending), limits = 4)]
struct ReadRules {
    #[worth_query(scope)]
    hub: String,
}
worth_query_operation!(Fire for Schema, input WorthQueryRecurringOccurrenceBinding);
worth_query_operation_reads!(Fire => [Id, Revision, Lifecycle]);
worth_query_operation_writes!(Fire => [Revision, Lifecycle]);

struct Recurrence;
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
            .operation_read_field(op, RuleIdentity::id())
            .operation_read_field(op, RuleFacts::revision())
            .operation_read_field(op, RuleFacts::due())
            .operation_read_field(op, RuleFacts::fired())
            .operation_read_field(op, RuleFacts::lifecycle())
            .operation_write(op, RuleFacts::revision())
            .operation_write(op, RuleFacts::due())
            .operation_write(op, RuleFacts::fired())
            .operation_write(op, RuleFacts::lifecycle()))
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
            .resolve_entity(RuleIdentity::id(), input.rule_id.clone())
            .map_err(|_| refused())?;
        reader
            .decision_field(&rule, RuleFacts::fired())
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
        let rule = effects.projected_entity(&target).map_err(refused)?;
        effects
            .write_field(&rule, RuleFacts::fired(), input.fired_count + 1)
            .map_err(refused)
    }
}
fn node_spec() -> WorthQueryDesktopTemporalNodeSpec {
    WorthQueryDesktopTemporalNodeSpec::from_fields(
        "fire_scheduled_rule",
        1,
        Recurrence::NODE,
        RuleIdentity::id(),
        RuleFacts::gate(),
        "court.schedule.temporal",
    )
}
impl WorthQueryApplicationConditionalBinding<Schema> for Recurrence {
    type Configuration = WorthQueryRecurringConfig;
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
                scope_field: RuleIdentity::id(),
                scope_value: "hub".to_owned(),
                invoker: Recurrence,
                identity_field: RuleIdentity::id(),
                revision_field: RuleFacts::revision(),
                lifecycle_field: RuleFacts::lifecycle(),
                active_lifecycle: RuleLifecycle::Active,
                completed_lifecycle: RuleLifecycle::Completed,
                due_field: WorthQueryTemporalDueField::new(RuleFacts::due()),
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
        }
    }
}
impl InstallableProgram for Program {
    type Schema = Schema;
}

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
        .field(RuleIdentity::id(), "rule".to_owned())
        .field(RuleFacts::revision(), 1)
        .field(RuleFacts::due(), 10)
        .field(RuleFacts::fired(), 0)
        .field(RuleFacts::lifecycle(), RuleLifecycle::Active)
        .field(RuleFacts::gate(), true);
    graph.bind_entity(seed)?;
    let link = WorthQueryApplicationRelationSeed::new(Rules::reference(), "link", hub, rule());
    graph.bind_relation(link)
}

fn open(path: &Path, clock: &WorthQueryAdmissionClock) -> Home<Program> {
    let authoring = Config {
        feature: Runtime::new(),
        recurrence: WorthQueryRecurringConfig::new(owner(), clock.clone()),
    };
    let config = WorthQueryHomeConfig::new(worth_query_default_build_id!(), (authoring,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, schema| seed(graph, schema));
    Home::open_directory(path, config).expect("open the recurring-rule Directory Home")
}

#[test]
fn schedule_catches_up_missed_occurrences_once_across_directory_reopen() {
    use RuleLifecycle::{Active, Completed};
    use WorthQueryTemporalCatchUpStatus::{CaughtUp, StepLimitReached};
    let path = std::env::temp_dir().join(format!("worth-session-schedule-{}", std::process::id()));
    std::fs::create_dir(&path).expect("create a fresh Directory Home");
    let clock = WorthQueryAdmissionClock::system();
    for (steps, status, fired, expected) in [
        (1, StepLimitReached, 1, (2, 20, 1, Active)),
        (4, CaughtUp, 2, (4, 30, 3, Completed)),
        (4, CaughtUp, 0, (4, 30, 3, Completed)),
    ] {
        let home = open(&path, &clock);
        let session = home.local_session(owner(), &clock).unwrap();
        let query = ReadRules { hub: "hub".into() };
        let before = session.query_result(query.clone()).unwrap();
        let version = before.receipt().inspect().basis().version();
        drop(before);
        let schedule = session.schedule();
        let policy = WorthQueryTemporalCatchUpPolicy::bounded(steps).unwrap();
        let now = WorthQueryClockCoordinate::from_nanoseconds(35);
        let report = schedule.catch_up_until::<Recurrence>(now, policy).unwrap();
        assert_eq!(report.status(), &status);
        assert_eq!(report.fired(), fired);
        let after = session.query_result(query).unwrap();
        let native_version = after.receipt().inspect().basis().version();
        assert_eq!(native_version, version + fired as u64);
        let [row]: [RuleRow; 1] = after.into_rows().try_into().unwrap();
        assert_eq!((row.revision, row.due, row.fired, row.lifecycle), expected);
        drop(report);
        home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    }
    std::fs::remove_dir_all(path).unwrap();
}
