use worth_query_decl::facade::{
    application_schema::{ApplicationSchema, ErasedApplicationSchemaDeclaration},
    conditional::{
        WorthQueryArtifactPosture, WorthQueryArtifactReuseEquivalence,
        WorthQueryComparatorRequirement, WorthQueryConditionalNodeRole,
        WorthQueryConditionalTrigger, WorthQueryMaintenancePosture,
        WorthQueryOutputEquivalenceRequirement, WorthQueryOutputRelationship,
        WorthQueryPortableConditionalNodeDeclaration, WorthQueryTemporalWake,
    },
};
use worth_query_host::facade::{
    application_contribution::WorthQueryOutputReadinessContractDenial,
    application_installation::WorthQueryApplicationPreparationDenial as PreparationDenial,
    domain::{
        WorthQueryClockCoordinate, WorthQueryClockSourceIdentity, WorthQueryClockTimelineIdentity,
        WorthQueryDomainOperationDefinition, WorthQueryNamedClock,
    },
    historical_cursor::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest},
    primary_graph::WorthQueryConditionalRuntimeInstallationDenialKind as RuntimeDenialKind,
    temporal_contribution::{
        pump_temporal_catch_up, pump_temporal_catch_up_until, IntervalAnchor, MissedTickPolicy,
        TemporalConditionSpec, WorthQueryDesktopClockSource, WorthQueryDesktopTemporalHomeBinding,
        WorthQueryTemporalCatchUpPolicy, WorthQueryTemporalCatchUpStatus,
    },
    WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeOpenRefusedPhase as Phase,
};

use super::{
    adapters::{
        desktop_node_spec, AuthControl, DesktopReminderClock, DesktopReminderDomain,
        DesktopReminderFamily, DesktopReminderOperation, InvokerControls, ReminderFireLog,
    },
    program::{
        installed, mutate_reminder, read_reminders, reminder_configuration,
        try_open_scheduled_home, ReminderSchedule,
    },
    schema::{DesktopReminderSchema, MutateReminderInput},
};

struct WallClock;
impl WorthQueryNamedClock for WallClock {
    const PORTABLE_IDENTITY: &'static str = "worth.query.court.reminder.wall-clock";
    const WAKE: WorthQueryTemporalWake = WorthQueryTemporalWake::WallClock;
}

type Definition = WorthQueryDomainOperationDefinition<
    DesktopReminderDomain,
    DesktopReminderOperation,
    DesktopReminderFamily,
>;

fn authored_definition(
    declaration: &ErasedApplicationSchemaDeclaration,
    condition: TemporalConditionSpec,
    wake: WorthQueryTemporalWake,
) -> Result<Definition, WorthQueryOutputReadinessContractDenial> {
    let baseline: Definition = desktop_node_spec().operation_definition(declaration)?;
    let mut semantics = baseline.semantics().clone();
    let gate = &semantics.conditional_nodes[0];
    let node = WorthQueryPortableConditionalNodeDeclaration::declare(
        gate.identity(),
        WorthQueryConditionalNodeRole::OperationGate,
    )
    .dependencies(gate.dependencies().iter().cloned())
    .outputs(gate.outputs().iter().cloned())
    .required_context(gate.required_context().iter().copied())
    .temporal(condition, wake)
    .comparison(
        WorthQueryComparatorRequirement::FoundationalContractEquivalence,
        WorthQueryOutputEquivalenceRequirement::ExactCanonicalValue,
    )
    .artifact_policy(
        WorthQueryArtifactReuseEquivalence::NotReusable,
        WorthQueryMaintenancePosture::Temporal,
        WorthQueryArtifactPosture::Ephemeral,
    )
    .output_relationship(WorthQueryOutputRelationship::IsOperationOutput)
    .finish()
    .map_err(WorthQueryOutputReadinessContractDenial::from_detail)?;
    semantics.conditional_nodes = vec![node];
    Ok(Definition::new(baseline.identity().clone(), semantics))
}

macro_rules! schedule {
    ($name:ident, $clock:ty, $condition:expr, $wake:ident) => {
        struct $name;
        impl ReminderSchedule for $name {
            type Clock = $clock;

            fn definition(
                declaration: &ErasedApplicationSchemaDeclaration,
            ) -> Result<Definition, WorthQueryOutputReadinessContractDenial> {
                authored_definition(declaration, $condition, WorthQueryTemporalWake::$wake)
            }
        }
    };
}

schedule!(
    After,
    DesktopReminderClock,
    TemporalConditionSpec::after(8),
    MonotonicClock
);
schedule!(
    Stale,
    DesktopReminderClock,
    TemporalConditionSpec::stale_after(11),
    MonotonicClock
);
schedule!(
    Debounce,
    DesktopReminderClock,
    TemporalConditionSpec::debounce(10),
    MonotonicClock
);
schedule!(
    Throttle,
    DesktopReminderClock,
    TemporalConditionSpec::throttle(13),
    MonotonicClock
);
schedule!(
    Absolute,
    WallClock,
    TemporalConditionSpec::AtOrAfterNanoseconds(100),
    WallClock
);
schedule!(
    Interval,
    WallClock,
    TemporalConditionSpec::interval(
        10,
        IntervalAnchor::ExplicitTick(104),
        MissedTickPolicy::SkipToLatest
    ),
    WallClock
);
schedule!(
    WrongClock,
    DesktopReminderClock,
    TemporalConditionSpec::at_or_after(100),
    WallClock
);
schedule!(
    ZeroInterval,
    WallClock,
    TemporalConditionSpec::interval(
        0,
        IntervalAnchor::ExplicitTick(104),
        MissedTickPolicy::SkipToLatest
    ),
    WallClock
);

fn first_occurrence<Schedule: ReminderSchedule, OtherClock: WorthQueryNamedClock>(
    due: u64,
    execution: &ExecutionRequest<'_, '_>,
) {
    let log = ReminderFireLog::default();
    let home = open::<Schedule>(log.clone(), execution).unwrap();
    mutate_reminder(&home, reminder(due, 0, 1), 1);
    let binding = installed(&home);
    let (_foreign_source, foreign_clock) = WorthQueryDesktopClockSource::<OtherClock>::new(
        WorthQueryClockSourceIdentity::declare("unbound-clock-source").unwrap(),
        WorthQueryClockTimelineIdentity::declare("unbound-clock-timeline").unwrap(),
        WorthQueryClockCoordinate::from_nanoseconds(0),
    );
    foreign_clock
        .advance_to(WorthQueryClockCoordinate::from_nanoseconds(due + 100))
        .unwrap();
    let unchanged = pump_temporal_catch_up(
        home.primary_graph(),
        home.active_branch(),
        binding.clock_handle(),
        execution,
        WorthQueryTemporalCatchUpPolicy::bounded(4).unwrap(),
    )
    .unwrap();
    assert_eq!(
        unchanged.status(),
        &WorthQueryTemporalCatchUpStatus::CaughtUp
    );
    assert_eq!(unchanged.fired(), 0);
    assert_eq!(pump_at(&home, due - 1, execution), 0);
    assert!(log.snapshot().is_empty());
    assert_eq!(pump_at(&home, due, execution), 1);
    let row = &read_reminders(&home)["i1"];
    assert_eq!(
        (row.revision, row.fired_count, row.lifecycle.as_str()),
        (2, 1, "completed")
    );
    assert_eq!(log.snapshot()[0].due, due);
}

fn reminder(due: u64, interval: u64, max_fires: u64) -> MutateReminderInput {
    MutateReminderInput {
        identity: "i1".into(),
        revision: 1,
        due,
        interval,
        max_fires,
        fired_count: 0,
        lifecycle: "active".into(),
    }
}

fn pump_at<Schedule: ReminderSchedule>(
    home: &super::program::ReminderHome<Schedule>,
    tick: u64,
    execution: &ExecutionRequest<'_, '_>,
) -> usize {
    let binding = installed(home);
    let result = pump_temporal_catch_up_until(
        home.primary_graph(),
        home.active_branch(),
        binding.as_ref(),
        binding.desktop_clock(),
        WorthQueryClockCoordinate::from_nanoseconds(tick),
        execution,
        WorthQueryTemporalCatchUpPolicy::bounded(4).unwrap(),
    )
    .unwrap();
    assert_eq!(result.status(), &WorthQueryTemporalCatchUpStatus::CaughtUp);
    result.fired()
}

fn assert_interval_successor(execution: &ExecutionRequest<'_, '_>) {
    let log = ReminderFireLog::default();
    let home = open::<Interval>(log.clone(), execution).unwrap();
    mutate_reminder(&home, reminder(104, 10, 2), 1);
    assert_eq!(pump_at(&home, 103, execution), 0);
    assert_eq!(pump_at(&home, 135, execution), 2);
    assert_eq!(
        log.snapshot()
            .iter()
            .map(|entry| entry.due)
            .collect::<Vec<_>>(),
        [104, 134],
    );
    assert_eq!(read_reminders(&home)["i1"].lifecycle, "completed");
}

fn open<Schedule: ReminderSchedule>(
    log: ReminderFireLog,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<
    super::program::ReminderHome<Schedule>,
    worth_query_host::facade::WorthQueryApplicationHomeOpenRefused<
        super::schema::DesktopReminderSchema,
        super::program::DesktopReminderProgram<Schedule>,
    >,
> {
    try_open_scheduled_home(
        WorthQueryApplicationHomeLocation::MemoryOnly,
        reminder_configuration(log, AuthControl::valid(), InvokerControls::default()),
        None,
        execution,
    )
}

fn execution_request() -> SerialRequest {
    SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(256 * 1024 * 1024)),
        CancellationSource::new().token(),
        None,
    )
}

#[test]
fn relative_conditions_wake_on_their_bound_monotonic_clock() {
    let serial = execution_request();
    let execution = ExecutionRequest::serial(&serial);
    first_occurrence::<After, WallClock>(8, &execution);
    first_occurrence::<Stale, WallClock>(11, &execution);
}

#[test]
fn debounce_and_throttle_wake_on_their_bound_monotonic_clock() {
    let serial = execution_request();
    let execution = ExecutionRequest::serial(&serial);
    first_occurrence::<Debounce, WallClock>(10, &execution);
    first_occurrence::<Throttle, WallClock>(13, &execution);
}

#[test]
fn absolute_deadline_wakes_on_the_bound_wall_clock() {
    let serial = execution_request();
    first_occurrence::<Absolute, DesktopReminderClock>(100, &ExecutionRequest::serial(&serial));
}

#[test]
fn wall_clock_interval_uses_its_explicit_anchor_and_skip_policy() {
    let serial = execution_request();
    assert_interval_successor(&ExecutionRequest::serial(&serial));
}

#[test]
fn home_refuses_a_mismatched_named_clock_and_a_zero_interval() {
    let serial = execution_request();
    let execution = ExecutionRequest::serial(&serial);
    let clock_denial = open::<WrongClock>(ReminderFireLog::default(), &execution)
        .err()
        .unwrap();
    let Phase::Preparation(PreparationDenial::ConditionalPublication(clock_denial)) =
        clock_denial.phase()
    else {
        panic!("clock mismatch must refuse conditional installation")
    };
    assert!(
        matches!(clock_denial.kind(), RuntimeDenialKind::Readiness(cause) if cause.detail() == "clock-wake-mismatch")
    );
    let duration_denial = open::<ZeroInterval>(ReminderFireLog::default(), &execution)
        .err()
        .unwrap();
    let Phase::Preparation(PreparationDenial::Contributions(duration_denial)) =
        duration_denial.phase()
    else {
        panic!("zero interval must refuse contribution preparation")
    };
    assert_eq!(
        duration_denial.readiness_denial().unwrap().detail(),
        "invalid-temporal-condition-duration"
    );
}

#[test]
fn desktop_condition_default_and_explicit_clock_use_the_same_wake_rule() {
    let schema = DesktopReminderSchema::declaration().unwrap();
    let absolute: Definition = desktop_node_spec()
        .with_temporal_condition(TemporalConditionSpec::at_or_after(100))
        .operation_definition(schema.erased())
        .unwrap();
    assert_eq!(
        absolute.semantics().conditional_nodes[0].trigger(),
        &WorthQueryConditionalTrigger::Temporal(WorthQueryTemporalWake::WallClock),
    );

    let interval_spec = desktop_node_spec()
        .with_wake(WorthQueryTemporalWake::WallClock)
        .with_temporal_condition(TemporalConditionSpec::interval(
            10,
            IntervalAnchor::ExplicitTick(104),
            MissedTickPolicy::SkipToLatest,
        ));
    assert!(interval_spec
        .first_due_from(WorthQueryClockCoordinate::<DesktopReminderClock>::from_nanoseconds(99))
        .is_err());
    let due = interval_spec
        .first_due_from(WorthQueryClockCoordinate::<WallClock>::from_nanoseconds(99))
        .unwrap();
    assert_eq!(due.nanoseconds(), 104);
    let interval: Definition = interval_spec.operation_definition(schema.erased()).unwrap();
    assert_eq!(
        interval.semantics().conditional_nodes[0].trigger(),
        &WorthQueryConditionalTrigger::Temporal(WorthQueryTemporalWake::WallClock),
    );
}
