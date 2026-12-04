//! Backpressure and terminal settlement through a Directory Home's upkeep thread.
mod cancellation;
mod seeded_handoff;

use crate::process::application::wal_first_commits::{append, open, payload};
use std::num::NonZeroU64;
use std::path::Path;

use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{PhysicalCommittedBacklogFailure, ServingPhysicalRuntime};
use worth_store_application::{
    ApplicationHomeCheckpointDenial as Denial, ApplicationHomeCheckpointLimits as Limits,
    ApplicationHomeCheckpointMaintenanceDenial as Upkeep, ApplicationHomeCheckpointOperation,
    StoreCommitDurability,
};

fn with_backlog<R>(
    location: &Path,
    execution: &ExecutionRequest<'_, '_>,
    payload_bytes: usize,
    action: impl FnOnce(&ApplicationHomeCheckpointOperation, &ServingPhysicalRuntime) -> R,
) -> R {
    let home = open(
        location,
        StoreCommitDurability::StrictFullSync,
        true,
        execution,
    );
    let operation = home
        .home
        .checkpoint_operation(Limits::default().with_wal_bytes(NonZeroU64::MIN))
        .unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    crate::media_case::with_world_serving(&home, |serving| {
        let payload = payload(1, payload_bytes);
        for key in 1..=128u8 {
            append(serving, [key; 32], &payload);
            if serving.committed_backlog_drain_due() {
                return action(&operation, serving);
            }
        }
        panic!("the acknowledged commits never reached the soft backlog bound");
    })
}

fn publication_stopped(
    result: &Result<Option<worth_store_application::ApplicationHomeCheckpoint>, Denial>,
) -> bool {
    matches!(
        result,
        Err(Denial::Maintenance(Upkeep::CommittedBacklog(
            PhysicalCommittedBacklogFailure::PublicationStopped,
        )))
    )
}

#[test]
fn stopped_background_publication_reaches_the_waiter_and_retirement() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    with_backlog(
        &directory.path().join("home"),
        &execution,
        32 << 10,
        |operation, serving| {
            serving.certification_fail_next_committed_frame_write();
            let result = operation.automatic_checkpoint_maintenance(&execution);
            assert!(
                publication_stopped(&result),
                "the background write failure did not reach its waiter"
            );
            assert!(publication_stopped(
                &operation.automatic_checkpoint_maintenance(&execution)
            ));
            assert!(publication_stopped(
                &operation.retire_checkpoint_maintenance().map(|()| None)
            ));
            assert!(publication_stopped(
                &operation.automatic_checkpoint_maintenance(&execution)
            ));
        },
    );
}
