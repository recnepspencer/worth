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

fn admit_media(root: &Path) -> crate::physical_runtime::MediaOwnedPhysicalRuntime {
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
    media
}

fn initialization(
    media: &crate::physical_runtime::MediaOwnedPhysicalRuntime,
) -> PhysicalRecordInitialization {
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
    let placement = placement(format);
    let access = PhysicalRecordAccessPolicy::builder().admit(format).unwrap();
    let journal =
        worth_store_ordered_journal::facade::OrderedJournalName::relational_canonical_commits();
    let registry = worth_store_ordered_journal::facade::OrderedJournalRegistry::declare(
        1,
        &[journal.as_str()],
        &[],
    )
    .unwrap();
    PhysicalRecordInitialization::new(format, placement, access, durability)
        .with_journal_registry(registry)
}

pub(in crate::physical_runtime) fn placement(
    format: AdmittedPhysicalRecordFormat,
) -> crate::physical_runtime::AdmittedRecordPlacementPolicy {
    PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap()
}

pub(in crate::physical_runtime) fn initialize(root: &Path) -> ServingPhysicalRuntime {
    let media = admit_media(root);
    let request = initialization(&media);
    let TransitionOutcome::Success(serving) = media.initialize_record_store(request).into_raw()
    else {
        panic!("record store initialization must succeed");
    };
    serving
}

pub(in crate::physical_runtime) fn reopen(root: &Path) -> ServingPhysicalRuntime {
    let media = admit_media(root);
    let request = initialization(&media);
    PhysicalStore::open_or_recover(
        media,
        request,
        crate::physical_runtime::PhysicalOpenMode::OpenExisting,
    )
    .expect("the fixture has released directory ownership")
    .runtime
}

#[test]
fn store_close_refuses_a_queued_admission_at_once_and_awaits_the_last_permit() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let executor = Arc::clone(serving.admit_parts().unwrap().dispatch_admission.executor());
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

#[test]
fn fenced_close_drains_a_real_root_capture_and_reopens_with_retained_handles() {
    use super::{ShutdownFenceDenial, ShutdownFlushPolicy};
    use crate::physical_runtime::durability::CertificationReadRootCaptureStage;
    use crate::physical_runtime::executor::RefusalDisposition;
    use crate::physical_runtime::{
        PhysicalMutationDeadline, PhysicalMutationIdempotencyIssuanceDenial,
        PhysicalMutationIdempotencyMaterial, PhysicalMutationPreparationStale,
        PhysicalMutationRequest, PhysicalOpenMode, PhysicalReadProtectionDenial, RecordAppendBatch,
    };

    let directory = tempfile::tempdir().unwrap();
    let serving = Arc::new(initialize(directory.path()));
    let store = serving.store_identity();
    let idle = serving.clone();
    let active = serving.clone();
    let late = serving.clone();
    let submission = late.record_submission();
    let key = submission
        .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new([8; 32]))
        .unwrap();
    let write = PhysicalMutationRequest::platform_durable(
        key,
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    );
    let placement = placement(AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    ));
    let batch = RecordAppendBatch::try_from_iter([vec![42; 96]]).unwrap();
    let capture = serving
        .admit_parts()
        .unwrap()
        .publication
        .pause_next_root_capture(CertificationReadRootCaptureStage::BeforeRootLock);
    let read = std::thread::spawn(move || {
        let reader = active
            .records()
            .expect("the already admitted root capture completes");
        (active, reader)
    });
    if !capture.await_arrival() {
        drop(capture);
        panic!("the physical root capture must arrive at its pause");
    }
    serving.begin_shutdown();
    assert!(matches!(
        submission
            .prepare_durable_append(batch, placement, write)
            .into_raw(),
        TransitionOutcome::Stale(PhysicalMutationPreparationStale::AdmissionStopped)
    ));

    let late_write =
        |submission: &crate::physical_runtime::PhysicalRecordSubmission| match submission
            .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new([7; 32]))
        {
            Err(PhysicalMutationIdempotencyIssuanceDenial::Shutdown(denial)) => denial,
            _ => panic!("a stale submission must refuse before issuing write authority"),
        };
    assert_eq!(late_write(&submission), ShutdownFenceDenial::ShuttingDown);
    assert_eq!(
        late_write(&late.record_submission()).disposition(),
        RefusalDisposition::CancelledOrShuttingDown,
    );
    assert!(matches!(
        idle.records(),
        Err(PhysicalReadProtectionDenial::Shutdown(
            ShutdownFenceDenial::ShuttingDown
        ))
    ));

    let (send, receive) = mpsc::channel();
    let closer = serving.clone();
    let finish = std::thread::spawn(move || {
        send.send(closer.finish_shutdown(ShutdownFlushPolicy::FlushAndClose))
            .unwrap();
    });
    assert!(matches!(
        receive.recv_timeout(Duration::from_millis(30)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    capture.release();
    let (active, reader) = read.join().unwrap();
    let report = receive
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();
    finish.join().unwrap();
    assert!(!report.already_shut_down);
    assert_eq!(report.drained_inflight_ops, 1);
    assert_eq!(
        idle.finish_shutdown(ShutdownFlushPolicy::ImmediateFenceClose)
            .unwrap(),
        super::ShutdownReport {
            already_shut_down: true,
            ..report.clone()
        },
    );
    assert_eq!(
        late_write(&submission),
        ShutdownFenceDenial::AlreadyShutDown
    );

    let media = admit_media(directory.path());
    let request = initialization(&media);
    let reopened = PhysicalStore::open_or_recover(media, request, PhysicalOpenMode::OpenExisting)
        .expect("the previous filesystem lease is released with every stale Arc still live");
    assert_eq!(reopened.runtime.store_identity(), store);
    assert_eq!(
        reopened.report.recovered_generation,
        report.final_materialized_generation
    );
    assert!(reopened.runtime.records().is_ok());
    assert!(matches!(
        active.records(),
        Err(PhysicalReadProtectionDenial::Shutdown(
            ShutdownFenceDenial::AlreadyShutDown
        ))
    ));
    drop((idle, active, late, reader, serving));
    reopened
        .runtime
        .finish_shutdown(ShutdownFlushPolicy::ImmediateFenceClose)
        .unwrap();
}
