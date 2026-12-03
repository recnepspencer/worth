//! Ask both schedule doors to reject proofs and clocks before opening a request.
use std::{
    error::Error,
    path::{Path, PathBuf},
};
use worth_query_host::{
    facade::{
        application_contribution::{
            WorthQueryAdvancementDenial, WorthQueryManagedComputationResourceDenial,
        },
        product::WorthQueryProductBranch,
        Disposition, Reportable, RetryHint, SessionScheduleDenial, WorthQueryApplicationHome,
        WorthQueryUserFacingRefusal,
    },
    Session,
};

use super::*;

pub(super) struct TestDirectory(PathBuf);

impl TestDirectory {
    pub(super) fn new(case: &str) -> Self {
        let name = format!("worth-session-schedule-{case}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).expect("create a fresh Directory Home");
        Self(path)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn config(
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryHomeConfig<'static, Schema, Program> {
    config_with_expiry(clock, None)
}

pub(super) fn config_with_expiry(
    clock: &WorthQueryAdmissionClock,
    time: Option<WorthQueryAdmissionTimeController>,
) -> WorthQueryHomeConfig<'static, Schema, Program> {
    let authoring = Config {
        feature: Runtime::new(),
        recurrence: ScheduleFixtureConfig {
            rule: WorthQueryRecurringConfig::new(owner(), clock.clone()),
            expires_caller_when_firing: time,
        },
    };
    WorthQueryHomeConfig::new(worth_query_default_build_id!(), (authoring,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, schema| seed(graph, schema))
}

pub(super) struct UninstalledRecurrence;

impl WorthQueryApplicationConditionalBinding<Schema> for UninstalledRecurrence {
    type Configuration = ScheduleFixtureConfig;
    type Installed = <Recurrence as WorthQueryApplicationConditionalBinding<Schema>>::Installed;
    type Operation = Fire;
    const IDENTITY: &'static str = "court.schedule.uninstalled";

    fn package_contract(
        declaration: &ErasedApplicationSchemaDeclaration,
    ) -> Result<ConditionalContract, ContractDenial> {
        Recurrence::package_contract(declaration)
    }

    fn install(
        config: Self::Configuration,
        producers: &WorthQueryApplicationConditionalProducerAccess<'_, Schema>,
        installation: &mut WorthQueryConditionalApplicationRuntimeInstallation<Schema>,
    ) -> Result<Self::Installed, WorthQueryConditionalRuntimeInstallationDenial> {
        Recurrence::install(config, producers, installation)
    }
}

type ClockHandle = WorthQueryConditionalClockHandle<Schema, Node, Clock>;

fn policy() -> WorthQueryTemporalCatchUpPolicy {
    WorthQueryTemporalCatchUpPolicy::bounded(1).unwrap()
}

fn assert_report(denial: &SessionScheduleDenial) {
    let summary = denial.user_summary();
    let report = summary.operator_report().expect("schedule denial report");
    assert_eq!(report.report_code(), denial.report_code());
}

fn check_both(
    session: &Session<'_, Program>,
    clock: &ClockHandle,
    authority: &worth_query_host::facade::temporal_contribution::WorthQueryDesktopClockHandle<
        Clock,
    >,
    check: impl Fn(&SessionScheduleDenial),
) {
    let schedule = session.schedule();
    let catch_up = schedule.catch_up_until::<Recurrence>(
        authority,
        WorthQueryClockCoordinate::from_nanoseconds(100),
        policy(),
    );
    for denial in [
        catch_up.unwrap_err(),
        schedule.next_wake(clock).unwrap_err(),
    ] {
        check(&denial);
        assert_report(&denial);
    }
}

fn check_diagnostic_sources(
    session: &Session<'_, Program>,
    handle: &ClockHandle,
    authority: &worth_query_host::facade::temporal_contribution::WorthQueryDesktopClockHandle<
        Clock,
    >,
    foreign_branch: WorthQueryProductBranch,
) {
    use SessionScheduleDenial as Denial;
    let missing = session
        .schedule()
        .catch_up_until::<UninstalledRecurrence>(
            authority,
            WorthQueryClockCoordinate::from_nanoseconds(100),
            policy(),
        )
        .unwrap_err();
    assert!(matches!(missing, Denial::TemporalBindingNotInstalled));
    assert_report(&missing);
    assert!(missing.source().is_none());

    let branch_denial = session
        .clone()
        .on_branch(foreign_branch)
        .schedule()
        .next_wake(handle)
        .unwrap_err();
    assert!(matches!(branch_denial, Denial::Branch(_)));
    assert_report(&branch_denial);
    assert!(branch_denial
        .source()
        .is_some_and(|cause| cause.is::<WorthQueryProductBranchAdmissionDenial>()));

    let clock_denial = session.schedule().next_wake(handle).unwrap_err();
    assert_report(&clock_denial);
    let source = clock_denial.source().unwrap();
    assert!(source.is::<WorthQueryConditionalClockObservationDenial>());
    let Denial::Clock(cause) = clock_denial else {
        panic!("expected clock-port refusal");
    };
    assert!(matches!(
        cause.kind(),
        WorthQueryConditionalClockObservationDenialKind::ForeignRuntime
    ));
    let catch_up = WorthQueryTemporalCatchUpDenial::ClockPort(cause);
    assert!(catch_up.user_summary().operator_report().is_some());
    let denial = Denial::CatchUp(catch_up);
    assert_report(&denial);
    let port = denial.source().unwrap();
    assert!(port.is::<WorthQueryTemporalCatchUpDenial>());
    assert!(port
        .source()
        .is_some_and(|cause| cause.is::<WorthQueryConditionalClockObservationDenial>()));
}

#[test]
fn schedule_rejects_foreign_and_expired_admission_with_diagnostic_sources() {
    use SessionScheduleDenial as Denial;
    let time = WorthQueryAdmissionTimeController::new().unwrap();
    time.hold();
    let clock = time.clock();
    let home = Home::<Program>::open_memory(config(&clock)).unwrap();
    // This other Home exposes its genuinely installed clock for foreign-handle cases.
    let clock_home = WorthQueryApplicationHome::open_memory(config(&clock)).unwrap();
    let installed = clock_home.runtime().conditional::<Recurrence>().unwrap();
    let handle = installed.temporal().clock_handle();
    let authority = installed.desktop_clock();
    let other = clock_home.local_session(owner(), &clock).unwrap();
    let local = home.local_session(owner(), &clock).unwrap();
    let session = home.session(local.principal());

    check_both(
        &home.session(other.principal()),
        handle,
        authority,
        |denial| {
            assert!(matches!(denial, Denial::ForeignPrincipal));
            assert!(denial.source().is_none());
        },
    );
    let foreign_clock = WorthQueryAdmissionTimeController::new().unwrap().clock();
    let foreign_proof = home.local_session(owner(), &foreign_clock).unwrap();
    check_both(
        &home
            .session(foreign_proof.principal())
            .with_clock(clock.clone()),
        handle,
        authority,
        |denial| {
            assert!(matches!(denial, Denial::ForeignPrincipal));
            assert!(denial.source().is_none());
        },
    );
    check_both(
        &session.clone().with_clock(foreign_clock),
        handle,
        authority,
        |denial| {
            assert!(matches!(
                denial,
                Denial::Execution(WorthQueryAdvancementDenial::Resource(
                    WorthQueryManagedComputationResourceDenial::ForeignAdmissionClock
                ))
            ));
            assert!(denial
                .source()
                .is_some_and(|cause| cause.is::<WorthQueryAdvancementDenial>()));
        },
    );

    check_diagnostic_sources(&session, handle, authority, clock_home.active_branch());

    time.advance(Duration::from_secs(61)).unwrap();
    check_both(&session, handle, authority, |denial| {
        assert!(matches!(denial, Denial::AuthenticationExpired));
        assert!(denial.source().is_none());
        assert_eq!(
            denial.disposition(),
            Disposition::Retry(RetryHint::WithFreshAuthority)
        );
    });

    // Earlier refusals used a later target. Catching up to this earlier
    // coordinate also confirms those calls left the Home-wide clock untouched.
    let report = home
        .local_session(owner(), &clock)
        .unwrap()
        .schedule()
        .catch_up_until::<Recurrence>(
            &home.desktop_clock::<Recurrence>().unwrap(),
            WorthQueryClockCoordinate::from_nanoseconds(10),
            policy(),
        )
        .unwrap();
    assert_eq!(report.fired(), 1);
    drop(report);
    drop(installed);
    clock_home
        .close_with(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap()
        .reclaim();
    home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
}
