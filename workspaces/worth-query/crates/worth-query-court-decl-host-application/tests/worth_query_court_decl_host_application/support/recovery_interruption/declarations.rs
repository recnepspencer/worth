//! Kill unified Store recovery, reopen repeatedly and compare with the
//! memory-only reference through subsequent commits.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use worth_execution::ExecutionRequest;
pub(crate) use worth_store::physical_runtime::PhysicalRecoveryYieldpointStage as Stage;
use worth_store::physical_runtime::{
    certification::CertificationPhysicalMutationCheckpoint, PhysicalRecoveryProcessYieldpoint,
};

use crate::crash_oracle::{assert_recovered, InFlight};
use crate::durable_run::{open, recorded_schema, world};
use crate::killed_child::{self, ChildEnd};
use crate::media_sweep::world_continuation::assert_continues_world;
use crate::process_kill::{self, Stop, SEED};

pub(crate) const STAGE_ENV: &str = "WORTH_RELATIONAL_HOME_RECOVERY_STAGE";
pub(crate) const LOCATION_ENV: &str = "WORTH_RELATIONAL_HOME_RECOVERY_LOCATION";
pub(crate) const MARKERS_ENV: &str = "WORTH_RELATIONAL_HOME_RECOVERY_MARKERS";
pub(crate) const RECOVERY_CHILD: &str =
    "process::relational::relational_home::recovery_interruption::recovery_interruption_child";

/// Leave an unpublished staging artifact that unified recovery must remove.
pub(crate) fn leave_staged_orphan(location: &Path) -> PathBuf {
    let orphan = location.join("staging/records/interrupted.pending");
    std::fs::write(&orphan, b"unpublished staging bytes").unwrap();
    orphan
}

pub(crate) fn prove_stage(
    stage: Stage,
    script: &crate::workload::Script,
    execution: &ExecutionRequest<'_, '_>,
) {
    let case = format!("seed {SEED:#x} recovery killed at {}", stage.label());
    let killed = process_kill::launch(Stop::Commit(
        CertificationPhysicalMutationCheckpoint::AfterWalDurability,
    ));
    let orphan = (stage == Stage::OrphansRemoved).then(|| leave_staged_orphan(&killed.location));
    let markers = tempfile::tempdir().unwrap();
    let label = PathBuf::from(stage.label());
    let environment: [(&str, &Path); 3] = [
        (STAGE_ENV, &label),
        (LOCATION_ENV, &killed.location),
        (MARKERS_ENV, markers.path()),
    ];
    let end = killed_child::run_and_kill_observing(
        RECOVERY_CHILD,
        &environment,
        &markers.path().join("reached"),
        &markers.path().join("finished"),
        || crate::incarnation::assert_contended(&killed.location),
    );
    assert_eq!(
        end,
        ChildEnd::KilledAtPark,
        "required recovery stage was not killed: {}",
        stage.label()
    );
    if let Some(orphan) = orphan {
        assert!(
            !orphan.exists(),
            "{case}: orphan must be removed before the kill"
        );
    }

    let home = open(&killed.location, execution)
        .unwrap_or_else(|refusal| panic!("{case}: recovery refused: {refusal:?}"));
    let commits = assert_recovered(
        execution,
        &home,
        script,
        &killed.acknowledged,
        &InFlight::Durable,
        &case,
    );
    let recovered = crate::workload::artifacts_of(execution, home.relational().runtime());
    home.close(execution);
    for attempt in ["second", "third"] {
        let again = world::open(
            &killed.location,
            crate::schema_transition::TARGET,
            false,
            execution,
        )
        .unwrap_or_else(|refusal| panic!("{case}: {attempt} recovery: {refusal:?}"));
        world::assert_holds(execution, &again.home, script, &recovered);
        if attempt == "third" {
            assert_continues_world(&killed.location, again, script, commits, execution, &case);
        } else {
            world::close(again, execution);
        }
    }
}

pub(crate) fn recover_child_at(label: OsString) {
    let stage = Stage::from_label(label.to_str().unwrap()).expect("a recovery stage label");
    let location = std::path::PathBuf::from(std::env::var_os(LOCATION_ENV).unwrap());
    let markers = std::path::PathBuf::from(std::env::var_os(MARKERS_ENV).unwrap());
    let request = crate::workload::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    let opened = open_with_yieldpoint(&location, &markers, stage, &execution);
    // The commit fixture includes a durable schema transition.
    let home = match opened {
        Err(refusal) if recorded_schema(&refusal) == Some(crate::schema_transition::TARGET) => {
            open(&location, &execution)
        }
        opened => opened,
    };
    home.expect("a recovery that never parks completes")
        .close(&execution);
    std::fs::write(markers.join("finished"), b"1").unwrap();
}

pub(crate) fn open_with_yieldpoint(
    location: &Path,
    markers: &Path,
    stage: Stage,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<
    worth_store_application::ReadmittedApplicationHome,
    worth_query_testkit_application_oracle::facade::home_opening::HomeOpeningRefused,
> {
    use worth_query_testkit_application_oracle::facade::home_opening;
    let yieldpoint = PhysicalRecoveryProcessYieldpoint::new(
        worth_execution::MonotonicClock::system(),
        stage,
        markers.join("reached"),
        markers.join("release"),
        markers.join("cancel"),
    );
    home_opening::open_with_recovery_yieldpoint(
        home_opening::request(
            location,
            crate::workload::runtime_builder(crate::schema_transition::SOURCE),
        ),
        yieldpoint,
        execution,
    )
}
