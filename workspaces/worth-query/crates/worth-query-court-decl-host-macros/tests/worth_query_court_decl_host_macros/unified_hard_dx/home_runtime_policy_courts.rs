//! Desktop Home policy reaches the installed owners and ordinary Host operations.
use std::{num::NonZeroUsize, sync::Arc};

use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_installation::ApplicationBuildIdentity,
    runtime::{
        CancellationToken, ExecutionAllocationPolicy, ExecutionAuthority, ExecutionAuthorityConfig,
        LeaseRequest,
    },
    BridgeDiagnosticsTier, BridgeRuntimePosture, ParallelAdmissionPolicy, SignalDiagnosticsTier,
    SignalRuntimePolicy, WorthQueryApplicationHome, WorthQueryHomeConfig,
    DEFAULT_HOST_EXECUTION_POLICY,
};

use super::actions::SetTaskState;
use super::program::{owner, seed, DaymarkHome, DaymarkProgram, DaymarkRuntime};
use super::schema::DaymarkSchema;

fn config(
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryHomeConfig<'static, DaymarkSchema, DaymarkProgram> {
    let build = ApplicationBuildIdentity::parse("5a5a5a5a-5a5a-5a5a-5a5a-5a5a5a5a5a5a").unwrap();
    WorthQueryHomeConfig::new(build, (DaymarkRuntime::new(),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed))
}

fn assert_bridge_policy(
    home: &DaymarkHome,
    posture: BridgeRuntimePosture,
    tier: BridgeDiagnosticsTier,
    route_artifacts: bool,
) {
    let report = home.bridge_policy_provenance_report().unwrap();
    assert_eq!(report.runtime_posture(), Some(posture));
    let [installed] = report.rows() else {
        panic!("one installed Bridge baseline is expected");
    };
    assert_eq!(installed.diagnostics_tier(), tier);
    assert_eq!(installed.route_artifacts(), route_artifacts);
}

fn lease_request() -> LeaseRequest {
    LeaseRequest {
        policy: DEFAULT_HOST_EXECUTION_POLICY,
        deadline: None,
        cancellation: CancellationToken::new(),
    }
}

#[test]
fn default_home_uses_operational_standard_and_serial_placement() {
    let home = WorthQueryApplicationHome::open_memory(config(&WorthQueryAdmissionClock::system()))
        .expect("default Home opens");
    assert_bridge_policy(
        &home,
        BridgeRuntimePosture::Operational,
        BridgeDiagnosticsTier::Standard,
        false,
    );
    assert!(matches!(
        home.primary_graph()
            .request_execution_lease(lease_request()),
        Err(worth_query_host::facade::primary_graph::WorthQueryExecutionLeaseDenial::Unavailable)
    ));
}

#[test]
fn home_reports_independent_bridge_and_signal_policies() {
    let parallel = ParallelAdmissionPolicy {
        balanced_min_parallel_tasks: 6,
        ..ParallelAdmissionPolicy::default()
    };
    let clock = WorthQueryAdmissionClock::system();
    for (posture, tier) in [
        (
            BridgeRuntimePosture::Development,
            BridgeDiagnosticsTier::Minimal,
        ),
        (
            BridgeRuntimePosture::Forensic,
            BridgeDiagnosticsTier::Exhaustive,
        ),
    ] {
        let home = WorthQueryApplicationHome::open_memory(
            config(&clock)
                .with_diagnostics_tier(tier)
                .with_signal_policy(
                    SignalRuntimePolicy::forensic().with_parallel_admission(parallel),
                )
                .with_runtime_posture(posture),
        )
        .expect("Home opens with independent Bridge and Signal policies");
        assert_bridge_policy(&home, posture, tier, true);
        let signal = home.materialize_signal_runtime_diagnostics().unwrap();
        assert_eq!(signal.graph.profile, SignalDiagnosticsTier::Forensic);
        assert_eq!(signal.parallel_admission, parallel);
    }
}

#[test]
fn home_operations_admit_against_the_callers_execution_authority() {
    let clock = WorthQueryAdmissionClock::system();
    let authority = Arc::new(
        ExecutionAuthority::try_construct(ExecutionAuthorityConfig {
            max_workers: NonZeroUsize::MIN,
            charged_memory_bytes: None,
        })
        .expect("one-worker authority"),
    );
    let home = WorthQueryApplicationHome::open_memory(
        config(&clock).with_execution_authority(Arc::clone(&authority)),
    )
    .expect("leased Home opens");
    {
        let lease = authority.request_lease(lease_request()).unwrap();
        home.primary_graph()
            .with_funded_host_advancement(ExecutionAllocationPolicy::Execution(&lease), |_| ())
            .expect("World runs under a child of the caller's lease");
    }
    home.session(&owner(&home, &clock))
        .run(SetTaskState {
            task: 1,
            state: "REVIEW".to_owned(),
        })
        .expect("the ordinary operation runs under installed World placement");
}
