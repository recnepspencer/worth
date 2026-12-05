//! A recurring rule declared with `#[derive(WorthQueryRecurringRule)]` over a
//! `Row::COL` record fires each missed occurrence once, pumped by the ordinary
//! `session.schedule().catch_up_until`, and keeps its progress across reopen.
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
        domain::{WorthQueryClockCoordinate, WorthQueryInstalledApplicationSchema},
        primary_graph::*,
        program_transition::worth_query_default_build_id,
        temporal_contribution::{
            WorthQueryRecurringConfig, WorthQueryRecurringGate, WorthQueryRecurringLifecycle,
            WorthQueryRecurringOccurrence, WorthQueryRecurringRule,
            WorthQueryTemporalCatchUpPolicy, WorthQueryTemporalCatchUpStatus,
        },
        worth_query_application_program, WorthQueryHomeConfig, DEFAULT_HOST_EXECUTION_POLICY,
    },
    Home, InstallableProgram,
};

use crate::test_directory::TestDirectory;

const NAMESPACE: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("court.recurring-rule");
worth_query_principal_issuer!(LocalIssuer);
worth_query_authentication_audience!(LocalAudience);
worth_query_authentication_method!(LocalMethod);

#[derive(WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "court.recurring-rule",
    name = "recurring_rule",
    members(Contribution)
)]
struct Schema;
#[derive(WorthQuerySchema)]
#[worth_query(fragment, name = "recurring_rule_records", bindings = Codecs, members(Owner, Mapping, Rule))]
struct Records;
worth_query_native_scalar_bindings!(Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}
#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(OwnerFacts), reference(Schema, Records))]
struct Owner;
#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MapsTo),
    reference(Schema, Records)
)]
struct Mapping;
#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(RuleFacts),
    relations(HubRules),
    reference(Schema, Records)
)]
struct Rule;
#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(Schema, Records))]
struct MapsTo;
#[derive(WorthQueryRelation)]
#[worth_query(to = Rule, from = Rule, reference(Schema, Records))]
struct HubRules;
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner)]
struct OwnerRecord {
    #[worth_query(equality, unique, read_only)]
    id: u64,
}
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
struct MappingRecord {
    #[worth_query(equality)]
    identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    status: WorthQueryPrincipalMappingStatus,
}
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = RuleFacts, fragment = Records, entity = Rule)]
struct RuleRecord {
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
worth_query_structured_value_binding!(BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(NAMESPACE, denial)
});
worth_query_principal_binding! {
    OwnerBinding in Schema, mapping Mapping => Owner {
        identity: MappingRecord::COL.identity,
        status: MappingRecord::COL.status,
        target: MapsTo,
        principal: OwnerRecord::COL.id,
    }
    context Desktop {
        idempotency: u64 = worth_query_identity!(NAMESPACE, idempotency),
        denial: BodyDenial,
    }
}
#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = Schema, root = Rule, namespace = NAMESPACE, member)]
struct RuleView {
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
struct ReadRules {
    #[worth_query(scope)]
    hub: String,
}

/// The whole recurring rule: identity, fire operation, its authorization,
/// invoker, projector, owner and caller-pumped clock.
#[derive(WorthQueryRecurringRule)]
#[worth_query(
    schema = Schema, identity = "court.recurring-rule.v1", operation = FireRule,
    context = Desktop, entity = Rule, record = RuleRecord, row = RuleView,
    query = ReadRulesBinding, link = HubRules, hub = "hub", principal_only,
    bindings = Codecs,
    schedule(schedule::ScheduleRecurrenceBinding => ScheduleRecurrenceHandler),
)]
struct Recurrence;

worth_query_application_program! {
    program Program for Schema {
        identity: "court.recurring-rule.program",
        contribution: Contribution {
            identity: "court.recurring-rule.contribution",
            members: [Records, OwnerBinding],
            conditionals: Config { recurrence: Recurrence },
        },
        feature: Feature => Definition / Runtime {
            identity: "court.recurring-rule.feature",
            query(ReadRulesBinding) { definition: ReadRulesQuery::definition(); };
            action schedule(
                schedule::ScheduleRecurrenceBinding, schedule::RecurrenceScheduled, ScheduleRecurrenceHandler
            ) as ScheduleRecurrenceAction {};
        }
    }
}
impl InstallableProgram for Program {
    type Schema = Schema;
}

fn owner() -> WorthQueryLocalProcessPrincipal {
    let identity = WorthQueryExternalPrincipalIdentity::new(LocalIssuer, "owner").unwrap();
    let lifetime = Duration::from_secs(60);
    WorthQueryLocalProcessPrincipal::new(identity, LocalAudience, LocalMethod, lifetime).unwrap()
}

/// One stand-up every 10 ns from 10 ns, three times; one weekly review from 100 ns.
fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    seed_rules: bool,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &schema.principal_binding(OwnerBinding::reference()).unwrap(),
        WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
        1_u64,
        owner().identity().clone(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    Recurrence::seed_hub(graph)?;
    if !seed_rules {
        return Ok(());
    }
    for (rule_id, due_ns, max_fires) in [("standup", 10, 3), ("weekly", 100, 2)] {
        let occurrence = WorthQueryRecurringOccurrence {
            rule_id: rule_id.to_owned(),
            revision: 1,
            due_ns,
            interval_ns: 10,
            max_fires,
            fired_count: 0,
        };
        Recurrence::seed_rule(graph, &occurrence)?;
    }
    Ok(())
}

fn config(
    clock: &WorthQueryAdmissionClock,
    seed_rules: bool,
) -> WorthQueryHomeConfig<'static, Schema, Program> {
    let authoring = Config {
        feature: Runtime::new(ScheduleRecurrenceHandler),
        recurrence: WorthQueryRecurringConfig::new(owner(), clock.clone()),
    };
    WorthQueryHomeConfig::new(worth_query_default_build_id!(), (authoring,))
        .with_clock(clock.clone())
        .with_initial_state(move |_, graph, schema| seed(graph, schema, seed_rules))
}

#[test]
fn a_derived_rule_fires_each_missed_occurrence_once_across_directory_reopen() {
    use WorthQueryRecurringLifecycle::{Active, Completed};
    use WorthQueryTemporalCatchUpStatus::{CaughtUp, StepLimitReached};
    let directory = TestDirectory::new("recurring-rule");
    let clock = WorthQueryAdmissionClock::system();
    // (steps, status, fired, stand-up (revision, due, fired, lifecycle))
    for (steps, status, fired, standup) in [
        (1, StepLimitReached, 1, (2, 20, 1, Active)),
        (4, CaughtUp, 2, (4, 30, 3, Completed)),
        (4, CaughtUp, 0, (4, 30, 3, Completed)),
    ] {
        let home = Home::<Program>::open_directory(directory.path(), config(&clock, true))
            .expect("open the recurring-rule Directory Home");
        let session = home.local_session(owner(), &clock).unwrap();
        let policy = WorthQueryTemporalCatchUpPolicy::bounded(steps).unwrap();
        let report = session
            .schedule()
            .catch_up_until::<Recurrence>(
                &home.desktop_clock::<Recurrence>().unwrap(),
                WorthQueryClockCoordinate::from_nanoseconds(35),
                policy,
            )
            .unwrap();
        assert_eq!((report.status(), report.fired()), (&status, fired));
        drop(report);
        let hub = ReadRules { hub: "hub".into() };
        let [standup_row, weekly]: [RuleView; 2] = session.query(hub).unwrap().try_into().unwrap();
        let row = (
            standup_row.revision,
            standup_row.due_ns,
            standup_row.fired_count,
            standup_row.lifecycle,
        );
        assert_eq!((standup_row.rule_id.as_str(), row), ("standup", standup));
        // A rule not yet due is untouched by every catch-up before it.
        assert_eq!(
            (weekly.rule_id.as_str(), weekly.revision, weekly.fired_count),
            ("weekly", 1, 0)
        );
        assert_eq!((weekly.due_ns, weekly.lifecycle), (100, Active));
        drop(session);
        home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    }
}

#[path = "recurring_rule_dx/on_fire.rs"]
mod on_fire;

#[path = "recurring_rule_dx/schedule.rs"]
mod schedule;
