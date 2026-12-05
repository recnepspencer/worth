//! Domain schema and callbacks for the recurring fire court.
use super::owner;

use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace, application_schema::fragment::*,
    authentication::*, worth_query_access_fragment, worth_query_effect, worth_query_identity,
    worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQuery,
    WorthQueryOneOf, WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        domain::{WorthQueryClockCoordinate, WorthQueryInstalledApplicationSchema},
        primary_graph::*,
        program_transition::worth_query_default_build_id,
        temporal_contribution::{
            WorthQueryRecurringConfig, WorthQueryRecurringFire, WorthQueryRecurringFireDenial,
            WorthQueryRecurringGate, WorthQueryRecurringLifecycle, WorthQueryRecurringOccurrence,
            WorthQueryRecurringRule,
        },
        worth_query_application_program, WorthQueryDomainRefusal, WorthQueryHomeConfig,
    },
    Home, InstallableProgram,
};

const NAMESPACE: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("court.recurring-fire");

#[derive(WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "court.recurring-fire",
    name = "recurring_fire",
    members(Contribution)
)]
pub struct Schema;
#[derive(WorthQuerySchema)]
#[worth_query(fragment, name = "recurring_rule_records", bindings = Codecs, members(Owner, Mapping, Rule, Project, Task))]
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
#[worth_query(entity, aspects(OwnerFacts), reference(Schema, Records))]
pub struct Owner;
#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MapsTo),
    reference(Schema, Records)
)]
pub struct Mapping;
#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(RuleFacts),
    relations(HubRules, RuleProject),
    reference(Schema, Records)
)]
pub struct Rule;
#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(Schema, Records))]
pub struct MapsTo;
#[derive(WorthQueryRelation)]
#[worth_query(to = Rule, from = Rule, reference(Schema, Records))]
pub struct HubRules;
#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ProjectFacts),
    relations(ProjectTasks),
    reference(Schema, Records)
)]
pub struct Project;
#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(TaskFacts, Option<TaskRemark>, Option<Exclusive<TaskStateCases>>), reference(Schema, Records))]
pub struct Task;
#[derive(WorthQueryRelation)]
#[worth_query(to = Project, from = Rule, reference(Schema, Records))]
pub struct RuleProject;
#[derive(WorthQueryRelation)]
#[worth_query(to = Task, from = Project, reference(Schema, Records))]
pub struct ProjectTasks;
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ProjectFacts, fragment = Records, entity = Project)]
pub struct ProjectRecord {
    #[worth_query(equality, unique, read_only)]
    id: String,
    accepts_tasks: bool,
}
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = TaskFacts, fragment = Records, entity = Task)]
pub struct TaskRecord {
    occurrence_due_ns: u64,
}
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = TaskRemark, fragment = Records, entity = Task)]
pub struct TaskNote {
    note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, WorthQueryOneOf)]
#[worth_query(bindings = Codecs, fragment = Records, entity = Task)]
pub enum TaskState {
    Open,
    Done,
}

worth_query_effect!(pub TaskCreated for Schema, payload worth_query_decl::facade::application_schema::UnitApplicationValueBinding);

worth_query_access_fragment! {
    task_access {
        creates: [Task];
        writes: [TaskRecord::COL.occurrence_due_ns];
        links: [ProjectTasks];
        reads_one_of: [TaskStateCases];
        writes_one_of: [TaskStateCases];
        removes_one_of: [TaskStateCases];
        reads_records: [TaskRemark];
        removes: [TaskRemark];
        emits: [TaskCreated];
    }
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner)]
pub struct OwnerRecord {
    #[worth_query(equality, unique, read_only)]
    id: u64,
}
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRecord {
    #[worth_query(equality)]
    identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    status: WorthQueryPrincipalMappingStatus,
}
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = RuleFacts, fragment = Records, entity = Rule)]
pub struct RuleRecord {
    #[worth_query(equality, unique, read_only)]
    rule_id: String,
    revision: u64,
    due_ns: u64,
    interval_ns: u64,
    max_fires: u64,
    fired_count: u64,
    lifecycle: WorthQueryRecurringLifecycle,
    #[worth_query(equality)]
    gate: WorthQueryRecurringGate,
}
worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(NAMESPACE, denial)
});
worth_query_principal_binding! {
    pub OwnerBinding in Schema, mapping Mapping => Owner {
        identity: MappingRecord::COL.identity,
        status: MappingRecord::COL.status,
        target: MapsTo,
        principal: OwnerRecord::COL.id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(NAMESPACE, idempotency),
        denial: BodyDenial,
    }
}
#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = Schema, root = Rule, namespace = NAMESPACE, member)]
pub struct RuleView {
    #[worth_query(field = RuleRecord::COL.rule_id)]
    rule_id: String,
    #[worth_query(field = RuleRecord::COL.revision)]
    revision: u64,
    #[worth_query(field = RuleRecord::COL.due_ns)]
    due_ns: u64,
    #[worth_query(field = RuleRecord::COL.interval_ns)]
    interval_ns: u64,
    #[worth_query(field = RuleRecord::COL.max_fires)]
    max_fires: u64,
    #[worth_query(field = RuleRecord::COL.fired_count)]
    fired_count: u64,
    #[worth_query(field = RuleRecord::COL.lifecycle)]
    lifecycle: WorthQueryRecurringLifecycle,
}
#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Schema, context = Desktop, namespace = NAMESPACE, member,
    result = RuleView, public = true, root = Rule, scope = RuleRecord::COL.rule_id, root_path(HubRules),
    order_by(RuleView::rule_id(), Ascending), limits = 64)]
pub struct ReadRules {
    #[worth_query(scope)]
    hub: String,
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = Schema, root = Task, namespace = NAMESPACE, member)]
pub struct TaskView {
    #[worth_query(field = TaskRecord::COL.occurrence_due_ns)]
    occurrence_due_ns: u64,
}
#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Schema, context = Desktop, namespace = NAMESPACE, member,
    result = TaskView, public = true, root = Task, scope = ProjectRecord::COL.id, root_path(ProjectTasks),
    order_by(TaskView::occurrence_due_ns(), Ascending), limits = 64)]
pub struct ReadTasks {
    #[worth_query(scope)]
    project: String,
}

/// The whole recurring rule: identity, fire operation, its authorization,
/// invoker, projector, owner and caller-pumped clock. The unqualified callback
/// names deliberately collide with locals in the generated invoker.
#[derive(WorthQueryRecurringRule)]
#[worth_query(
    schema = Schema, identity = "court.recurring-fire.v1", operation = FireRule,
    context = Desktop, entity = Rule, record = RuleRecord, row = RuleView,
    query = ReadRulesBinding, link = HubRules, hub = "hub", principal_only,
    bindings = Codecs, on_fire = __worth_effects, prepare_fire(__worth_reader, ProjectDecision),
    access(
        read_entities: [Rule, Project];
        read_relations: [RuleProject];
        read_fields: [RuleRecord::COL.fired_count, ProjectRecord::COL.accepts_tasks];
        include: [task_access];
    ),
)]
pub struct Recurrence;

type ProjectDecision = (WorthQueryInvariantMutationTarget<Schema, Project>, bool);

fn __worth_reader(
    _: WorthQueryRecurringFire<'_>,
    rule: &WorthQueryInvariantEntityIdentity<Schema, Rule>,
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, FireRule>,
) -> Result<ProjectDecision, WorthQueryRecurringFireDenial> {
    let links = reader
        .decision_relations_from(RuleProject::reference(), rule)
        .unwrap();
    let [link] = links.as_slice() else {
        return Err(
            WorthQueryDomainRefusal::new("project_missing", "Missing project alpha.")
                .unwrap()
                .into(),
        );
    };
    let project = link.to();
    reader
        .require_decision_entity(project, Project::reference())
        .unwrap();
    let accepts_tasks = reader
        .decision_field(project, ProjectRecord::COL.accepts_tasks)
        .unwrap()
        .expect("the project has an acceptance policy");
    Ok((reader.mutation_target(project).unwrap(), accepts_tasks))
}

fn __worth_effects(
    fire: WorthQueryRecurringFire<'_>,
    _: &WorthQueryApplicationEffectEntity<Schema, Rule>,
    (project, accepts_tasks): ProjectDecision,
    effects: &mut WorthQueryApplicationEffectProgramBuilder<
        Schema,
        FireRule,
        WorthQueryRecurringOccurrence,
        Rule,
    >,
) -> Result<(), WorthQueryRecurringFireDenial> {
    let project = effects.projected_entity(&project).unwrap();
    let task = effects
        .create_entity_in_context(&project, Task::reference(), fire.entity_key().unwrap())
        .unwrap();
    effects
        .initialize_field(&task, TaskRecord::COL.occurrence_due_ns, fire.due_ns())
        .unwrap();
    effects
        .link(
            ProjectTasks::reference(),
            format!("task:{}", fire.fire_number()),
            &project,
            &task,
        )
        .unwrap();
    effects.emit(TaskCreated::reference(), ()).unwrap();
    // Refuse after staging all the domain effects, including the link.
    if !accepts_tasks {
        return Err(WorthQueryDomainRefusal::new(
            "project_closed",
            "This project does not accept tasks.",
        )
        .unwrap()
        .into());
    }
    Ok(())
}

worth_query_application_program! {
    pub program Program for Schema {
        identity: "court.recurring-fire.program",
        contribution: Contribution {
            identity: "court.recurring-fire.contribution",
            members: [Records, OwnerBinding, TaskCreated],
            conditionals: Config { recurrence: Recurrence },
        },
        feature: Feature => Definition / Runtime {
            identity: "court.recurring-fire.feature",
            query(ReadRulesBinding) { definition: ReadRulesQuery::definition(); };
            query(ReadTasksBinding) { definition: ReadTasksQuery::definition(); };
        }
    }
}
impl InstallableProgram for Program {
    type Schema = Schema;
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    accepts_tasks: Option<bool>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &schema.principal_binding(OwnerBinding::reference()).unwrap(),
        WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
        1_u64,
        owner().identity().clone(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    Recurrence::seed_hub(graph)?;
    Recurrence::seed_rule(
        graph,
        &WorthQueryRecurringOccurrence {
            rule_id: "standup".to_owned(),
            revision: 1,
            due_ns: 10,
            interval_ns: 10,
            max_fires: 4,
            fired_count: 0,
        },
    )?;
    let project_key = || WorthQueryApplicationEntityKey::new("project").unwrap();
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Project::reference(), project_key())
            .field(ProjectRecord::COL.id, "project".to_owned())
            .field(
                ProjectRecord::COL.accepts_tasks,
                accepts_tasks.unwrap_or_default(),
            ),
    )?;
    if accepts_tasks.is_none() {
        return Ok(());
    }
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        RuleProject::reference(),
        "standup-project",
        WorthQueryApplicationEntityKey::new("rule:standup").unwrap(),
        project_key(),
    ))
}

fn config(
    clock: &WorthQueryAdmissionClock,
    accepts_tasks: Option<bool>,
) -> WorthQueryHomeConfig<'static, Schema, Program> {
    let authoring = Config {
        feature: Runtime::new(),
        recurrence: WorthQueryRecurringConfig::new(owner(), clock.clone()),
    };
    WorthQueryHomeConfig::new(worth_query_default_build_id!(), (authoring,))
        .with_clock(clock.clone())
        .with_initial_state(move |_, graph, schema| seed(graph, schema, accepts_tasks))
}

#[path = "on_fire/courts.rs"]
mod courts;
