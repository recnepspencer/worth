//! Store close drives the instance executor: closing a real filesystem Store
//! home begins the executor's shutdown, which refuses a queued admission at
//! once, and close tears nothing down until the last held permit is released.
use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;
use std::sync::{mpsc, Arc};
use std::time::Duration;

use worth_execution::MonotonicClock;
use worth_proof::TransitionOutcome;
use worth_store_physical_backend::FilesystemAccessPosture;

use crate::physical_runtime::executor::{AdmissibleWork, ExecutorRefusal, IoLane};
use crate::physical_runtime::{
    AdmittedPhysicalRecordFormat, CheckpointMemoryLimit, FilesystemMediaAdmission,
    GroupCommitDelay, GroupCommitLimit, IdempotencyRetentionGenerations,
    LiveIdempotencyBindingLimit, ManifestEntryCapacity, PendingUnresolvedMutationLimit,
    PhysicalCheckpointPolicy, PhysicalDurabilityDeclaration, PhysicalIdempotencyPolicy,
    PhysicalRecordAccessPolicy, PhysicalRecordFormatDeclaration, PhysicalRecordInitialization,
    PhysicalRecordPlacementPolicy, PhysicalRuntimeAdmission, PhysicalStore, PhysicalWalPolicy,
    RetainedWalTailLimit, ServingPhysicalRuntime, WalSegmentByteLimit, WalSegmentInventoryLimit,
};

/// A fresh Store home initialized through production admission.
fn initialize(root: &Path) -> ServingPhysicalRuntime {
    let runtime = PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(MonotonicClock::system(), root).unwrap(),
    )
    .unwrap();
    let TransitionOutcome::Success(media) = runtime
        .try_admit_filesystem_media(FilesystemMediaAdmission::production(
            FilesystemAccessPosture::CoordinatedServiceAccount,
        ))
        .into_raw()
    else {
        panic!("filesystem media admission must succeed");
    };
    let TransitionOutcome::Success(durability) = PhysicalDurabilityDeclaration::builder()
        .group_commit(
            GroupCommitLimit::new(NonZeroU32::new(8).unwrap()),
            GroupCommitDelay::new(NonZeroU64::new(1).unwrap()),
        )
        .wal(PhysicalWalPolicy::segmented(
            WalSegmentByteLimit::new(NonZeroU64::new(1 << 20).unwrap()),
            WalSegmentInventoryLimit::new(NonZeroU32::new(64).unwrap()),
        ))
        .idempotency(PhysicalIdempotencyPolicy::new(
            IdempotencyRetentionGenerations::new(NonZeroU64::new(4).unwrap()),
            PendingUnresolvedMutationLimit::new(NonZeroU32::new(64).unwrap()),
            LiveIdempotencyBindingLimit::new(NonZeroU32::new(256).unwrap()),
        ))
        .checkpoint(PhysicalCheckpointPolicy::fuzzy(
            CheckpointMemoryLimit::new(NonZeroU64::new(1 << 20).unwrap()),
            RetainedWalTailLimit::new(NonZeroU64::new(16 << 20).unwrap()),
        ))
        .admit(media.physical_durability_admission_basis().unwrap())
        .into_raw()
    else {
        panic!("qualified media admits the durability policy");
    };
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    let placement = PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap();
    let access = PhysicalRecordAccessPolicy::builder().admit(format).unwrap();
    let request = PhysicalRecordInitialization::new(format, placement, access, durability);
    let TransitionOutcome::Success(serving) = media.initialize_record_store(request).into_raw()
    else {
        panic!("record store initialization must succeed");
    };
    serving
}

#[test]
fn store_close_refuses_a_queued_admission_at_once_and_awaits_the_last_permit() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let executor = Arc::clone(serving.parts.scheduler_admission.executor());
    let background = AdmissibleWork::shutdown_bound(IoLane::BackgroundMaintenance);
    // Fill the background share: the first bounded wait that expires proves
    // every background permit is held here.
    let mut held = Vec::new();
    let clock = MonotonicClock::system();
    loop {
        let deadline = clock.deadline_at(clock.now() + Duration::from_millis(20));
        match executor
            .gate()
            .acquire(&background.with_deadline(&deadline))
        {
            Ok(permit) => held.push(permit),
            Err(refusal) => {
                assert_eq!(refusal, ExecutorRefusal::DeadlineExpired);
                break;
            }
        }
    }
    assert!(!held.is_empty());
    let (refused, refusal) = mpsc::channel();
    let waiter = {
        let executor = Arc::clone(&executor);
        std::thread::spawn(move || {
            let queued = executor.gate().acquire(&background).err();
            refused.send(queued).unwrap();
        })
    };
    while executor.gate().observe().waiting_background != 1 {
        std::thread::yield_now();
    }

    let (closed, close) = mpsc::channel();
    let closer = std::thread::spawn(move || {
        let outcome = serving.close();
        closed.send(()).unwrap();
        drop(outcome);
    });
    assert_eq!(
        refusal.recv_timeout(Duration::from_secs(30)).unwrap(),
        Some(ExecutorRefusal::ShuttingDown),
        "close refuses the queued admission without waiting for a permit"
    );
    assert!(executor.gate().is_shutting_down());
    assert!(
        close.recv_timeout(Duration::from_millis(100)).is_err(),
        "close waits for quiescence while a permit is held"
    );
    drop(held);
    close
        .recv_timeout(Duration::from_secs(30))
        .expect("the last released permit wakes close");
    closer.join().unwrap();
    waiter.join().unwrap();
    let after = AdmissibleWork::shutdown_bound(IoLane::ForegroundRead);
    assert_eq!(
        executor.admit_effect(&after, &[]).err(),
        Some(ExecutorRefusal::ShuttingDown)
    );
}
