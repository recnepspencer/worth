use super::{runtime_ops::seed_reminder_graph, *};
use std::path::PathBuf;
use worth_query_host::facade::{
    application_contribution::with_bootstrap_advancement_from_request,
    application_installation::{
        ApplicationBuildIdentity, WorthQueryApplicationLimits, WorthQueryApplicationProgramRoster,
    },
    historical_cursor::ExecutionRequest,
    WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeOpenRefused,
    WorthQueryApplicationHomeRequest,
};

pub fn open_memory_home_with_mismatched_due_field(
    fire_log: ReminderFireLog,
    auth: AuthControl,
    execution: &ExecutionRequest<'_, '_>,
) -> ReminderHome {
    open_home_at(
        WorthQueryApplicationHomeLocation::MemoryOnly,
        fire_log,
        auth,
        InvokerControls::default(),
        true,
        None,
        None,
        execution,
    )
}

pub fn open_memory_home_with_controls(
    fire_log: ReminderFireLog,
    auth: AuthControl,
    controls: InvokerControls,
    limits: Option<WorthQueryApplicationLimits>,
    execution: &ExecutionRequest<'_, '_>,
) -> ReminderHome {
    open_home_at(
        WorthQueryApplicationHomeLocation::MemoryOnly,
        fire_log,
        auth,
        controls,
        false,
        None,
        limits,
        execution,
    )
}

pub fn open_memory_home_with_observation_limit(
    fire_log: ReminderFireLog,
    auth: AuthControl,
    controls: InvokerControls,
    max_due_wakes_per_observation: usize,
    execution: &ExecutionRequest<'_, '_>,
) -> ReminderHome {
    open_home_at(
        WorthQueryApplicationHomeLocation::MemoryOnly,
        fire_log,
        auth,
        controls,
        false,
        Some(max_due_wakes_per_observation),
        None,
        execution,
    )
}

pub fn open_memory_home(
    fire_log: ReminderFireLog,
    auth: AuthControl,
    execution: &ExecutionRequest<'_, '_>,
) -> ReminderHome {
    open_home_at(
        WorthQueryApplicationHomeLocation::MemoryOnly,
        fire_log,
        auth,
        InvokerControls::default(),
        false,
        None,
        None,
        execution,
    )
}

pub fn open_directory_home(
    location: PathBuf,
    fire_log: ReminderFireLog,
    auth: AuthControl,
    execution: &ExecutionRequest<'_, '_>,
) -> ReminderHome {
    open_directory_home_with_limits(location, fire_log, auth, None, execution)
}

pub fn open_directory_home_with_limits(
    location: PathBuf,
    fire_log: ReminderFireLog,
    auth: AuthControl,
    custom_limits: Option<WorthQueryApplicationLimits>,
    execution: &ExecutionRequest<'_, '_>,
) -> ReminderHome {
    open_directory_home_configured(
        location,
        fire_log,
        auth,
        InvokerControls::default(),
        custom_limits,
        execution,
    )
}

pub fn open_directory_home_configured(
    location: PathBuf,
    fire_log: ReminderFireLog,
    auth: AuthControl,
    controls: InvokerControls,
    custom_limits: Option<WorthQueryApplicationLimits>,
    execution: &ExecutionRequest<'_, '_>,
) -> ReminderHome {
    open_home_at(
        WorthQueryApplicationHomeLocation::Directory(location),
        fire_log,
        auth,
        controls,
        false,
        None,
        custom_limits,
        execution,
    )
}

#[allow(clippy::too_many_arguments)]
fn open_home_at(
    location: WorthQueryApplicationHomeLocation,
    fire_log: ReminderFireLog,
    auth: AuthControl,
    controls: InvokerControls,
    use_mismatched_due_field: bool,
    max_due_wakes_per_observation: Option<usize>,
    custom_limits: Option<WorthQueryApplicationLimits>,
    execution: &ExecutionRequest<'_, '_>,
) -> ReminderHome {
    let mut configuration = reminder_configuration(fire_log, auth, controls);
    configuration.use_mismatched_due_field = use_mismatched_due_field;
    configuration.max_due_wakes_per_observation = max_due_wakes_per_observation;
    try_open_scheduled_home(location, configuration, custom_limits, execution)
        .unwrap_or_else(|denial| panic!("desktop reminder Home open failed: {denial:?}"))
}

pub(in super::super) fn reminder_configuration<Clock: domain::WorthQueryNamedClock>(
    fire_log: ReminderFireLog,
    auth: AuthControl,
    controls: InvokerControls,
) -> DesktopReminderConfig<Clock> {
    let (clock_source, _clock_handle) = WorthQueryDesktopClockSource::new(
        domain::WorthQueryClockSourceIdentity::declare(
            "worth.query.court.desktop-reminder.clock-source",
        )
        .expect("clock source identity valid"),
        domain::WorthQueryClockTimelineIdentity::declare(
            "worth.query.court.desktop-reminder.timeline",
        )
        .expect("clock timeline identity valid"),
        domain::WorthQueryClockCoordinate::from_nanoseconds(0),
    );
    DesktopReminderConfig {
        clock_source,
        fire_log,
        auth,
        controls,
        use_mismatched_due_field: false,
        max_due_wakes_per_observation: None,
    }
}

pub(in super::super) fn try_open_scheduled_home<Schedule: ReminderSchedule>(
    location: WorthQueryApplicationHomeLocation,
    config: DesktopReminderConfig<Schedule::Clock>,
    custom_limits: Option<WorthQueryApplicationLimits>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<
    ReminderHome<Schedule>,
    WorthQueryApplicationHomeOpenRefused<DesktopReminderSchema, DesktopReminderProgram<Schedule>>,
> {
    let limits = custom_limits.unwrap_or_else(|| {
        WorthQueryApplicationLimits::ordinary_serial(
            worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system(),
        )
        .with_signal_budget(primary_graph::SignalConditionalEvaluationBudget::development())
    });
    let request = WorthQueryApplicationHomeRequest::new(
        location,
        validated_program::<Schedule>(),
        WorthQueryApplicationProgramRoster::new(),
        DesktopReminderSchema::declaration().unwrap(),
        (config,),
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        limits,
        |_, graph, installed| {
            let principal = installed
                .principal_binding(ReminderPrincipalBinding::reference())
                .unwrap();
            seed_reminder_graph(graph, &principal);
            Ok(())
        },
    );
    with_bootstrap_advancement_from_request(*execution, |phase| request.open_in_advancement(&phase))
        .expect("bootstrap advancement opens")
}
