//! Reopening a Directory Home recovers commits that were judged at their own
//! admission instant: recovery never re-judges them against a later clock.
use worth_query_host::facade::WorthQueryHomeCloseOptions;
use crate::time::{controlled_at, unix_nanos};
use std::path::PathBuf;
use worth_query_host::facade::runtime::time::ControlledTime;

use super::program::{open_directory, owner};
use super::schema::StampLot;
use super::{at, date, lot};

fn temp_home_path(label: &str) -> PathBuf {
    let mut path =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("admission-time-{label}"));
    path.set_extension(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&path);
    path
}

fn stamp_last_day(clock: &std::sync::Arc<ControlledTime>, path: &std::path::Path, clean: bool) {
    let home = open_directory(path, clock.clone());
    let last_day = date(2026, 11, 26);
    home.session(owner(&home))
        .run(StampLot {
            lot: 1,
            effective_on: last_day,
            expires_on: last_day,
        })
        .expect("valid on its last Mountain day");
    if clean {
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("Home closes")
            .reclaim();
    }
}

#[test]
fn a_directory_home_reopens_its_stamped_commit_after_the_lot_has_expired() {
    for clean in [true, false] {
        let path = temp_home_path(if clean { "clean" } else { "dropped" });
        let clock = controlled_at(at(2026, 11, 27, 1, 30));
        stamp_last_day(&clock, &path, clean);
        // Weeks later the lot is long expired, yet its commit was judged then.
        clock.set_wall_unix_nanos(unix_nanos(at(2026, 12, 15, 12, 0)));
        let home = open_directory(&path, clock.clone());
        let recovered = lot(&home);
        assert_eq!(recovered.expires_on, date(2026, 11, 26));
        assert_eq!(recovered.stamped_at, at(2026, 11, 27, 1, 30));
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("Home closes")
            .reclaim();
    }
}

#[test]
fn directory_home_reopen_reselects_bridge_and_signal_runtime_policy() {
    use worth_query_host::facade::{
        BridgeDiagnosticsTier, BridgeRuntimePosture, SignalDiagnosticsTier, SignalRuntimePolicy,
        WorthQueryApplicationHome, WorthQueryHomeOpenDisposition,
    };

    let path = temp_home_path("runtime-policy");
    let clock = controlled_at(at(2026, 11, 27, 1, 30));
    let home = WorthQueryApplicationHome::open_directory(
        &path,
        super::program::config(Some(clock.clone()))
            .with_runtime_posture(BridgeRuntimePosture::Development)
            .with_diagnostics_tier(BridgeDiagnosticsTier::Minimal),
    )
    .expect("create Directory Home with configured Bridge");
    let report = home.bridge_policy_provenance_report();
    assert_eq!(
        report.runtime_posture(),
        Some(BridgeRuntimePosture::Development)
    );
    assert_eq!(
        report.rows()[0].diagnostics_tier(),
        BridgeDiagnosticsTier::Minimal
    );
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .expect("checkpoint original Home")
        .reclaim();

    let reopened = WorthQueryApplicationHome::open_directory(
        &path,
        super::program::config(Some(clock))
            .with_signal_policy(SignalRuntimePolicy::forensic())
            .with_runtime_posture(BridgeRuntimePosture::Forensic)
            .with_diagnostics_tier(BridgeDiagnosticsTier::Exhaustive),
    )
    .expect("reopen under freshly installed runtime policy");
    assert_eq!(
        reopened.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    let report = reopened.bridge_policy_provenance_report();
    assert_eq!(
        report.runtime_posture(),
        Some(BridgeRuntimePosture::Forensic)
    );
    assert_eq!(
        report.rows()[0].diagnostics_tier(),
        BridgeDiagnosticsTier::Exhaustive
    );
    let signal = reopened.materialize_signal_runtime_diagnostics().unwrap();
    assert_eq!(signal.graph.profile, SignalDiagnosticsTier::Forensic);
    reopened
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .expect("retire reopened Home")
        .reclaim();
}
