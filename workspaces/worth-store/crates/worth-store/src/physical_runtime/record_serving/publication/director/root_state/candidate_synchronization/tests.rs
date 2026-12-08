//! The canonical-order take loop that runs a publication's candidate
//! synchronizations, on real worker threads. `Err` stands for a denied or
//! indeterminate synchronization. The cases mirror
//! `specs/lean/candidate_synchronization_fanout`.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Barrier;

use worth_proof::TransitionOutcome;
use worth_store_physical_backend::FilesystemAccessPosture;

use super::{capacity_worker_bound, every_taken_and, take_in_canonical_order, WORKERS};
use crate::physical_runtime::{
    AdmittedPhysicalRecordFormat, CheckpointMemoryLimit, FilesystemMediaAdmission,
    GroupCommitDelay, GroupCommitLimit, IdempotencyRetentionGenerations,
    LiveIdempotencyBindingLimit, ManifestEntryCapacity, PendingUnresolvedMutationLimit,
    PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome,
    PhysicalCheckpointPolicy, PhysicalCheckpointRequest, PhysicalDurabilityDeclaration,
    PhysicalIdempotencyPolicy, PhysicalMutationDeadline, PhysicalMutationIdempotencyMaterial,
    PhysicalMutationOutcome, PhysicalMutationPreparationSuccess, PhysicalMutationRequest,
    PhysicalRecordAccessPolicy, PhysicalRecordFormatDeclaration, PhysicalRecordInitialization,
    PhysicalRecordPlacementPolicy, PhysicalRuntimeAdmission, PhysicalStore, PhysicalWalPolicy,
    PhysicalWorkCapacity, PhysicalWorkProfileDeclaration, RecordAppendBatch, RecordByteLimit,
    RetainedWalTailLimit, WalSegmentByteLimit, WalSegmentInventoryLimit,
};

const WORKER_COUNTS: [usize; 4] = [1, 2, 4, 16];

fn run(
    count: usize,
    workers: usize,
    fails: &[usize],
) -> (Vec<Option<Result<usize, usize>>>, Vec<usize>) {
    let executions = (0..count).map(|_| AtomicUsize::new(0)).collect::<Vec<_>>();
    let drain_hooks = AtomicUsize::new(0);
    let results = take_in_canonical_order(
        count,
        workers,
        |index| {
            executions[index].fetch_add(1, Ordering::Relaxed);
            if fails.contains(&index) {
                Err(index)
            } else {
                Ok(index)
            }
        },
        Result::is_err,
        |_| false,
        || {
            drain_hooks.fetch_add(1, Ordering::Relaxed);
        },
    );
    assert_eq!(drain_hooks.load(Ordering::Relaxed), 0);
    let executions = executions
        .iter()
        .map(|count| count.load(Ordering::Relaxed))
        .collect();
    (results, executions)
}

#[test]
fn every_index_is_taken_exactly_once_when_nothing_fails() {
    for workers in WORKER_COUNTS {
        for count in [0, 1, 5, 40] {
            let (results, executions) = run(count, workers, &[]);
            assert!(
                executions.iter().all(|&taken| taken == 1),
                "{workers} workers, {count} artifacts"
            );
            assert_eq!(
                results,
                (0..count).map(|index| Some(Ok(index))).collect::<Vec<_>>()
            );
            assert!(every_taken_and(&results, Result::is_ok));
        }
    }
}

#[test]
fn a_failure_refuses_and_leaves_only_later_indices_untaken() {
    for workers in WORKER_COUNTS {
        for failed in [0, 7, 39] {
            let (results, executions) = run(40, workers, &[failed]);
            assert!(executions.iter().all(|&taken| taken <= 1));
            assert_eq!(results[failed], Some(Err(failed)));
            for (index, result) in results.iter().enumerate() {
                if index <= failed {
                    assert!(
                        result.is_some(),
                        "{workers} workers left {index} untaken before {failed}"
                    );
                } else if let Some(result) = result {
                    assert_eq!(*result, Ok(index));
                }
            }
            assert!(!every_taken_and(&results, Result::is_ok));
        }
    }
}

#[test]
fn one_worker_takes_exactly_the_serial_prefix() {
    let (results, _) = run(40, 1, &[7, 20]);
    for (index, result) in results.iter().enumerate() {
        match index {
            0..7 => assert_eq!(*result, Some(Ok(index))),
            7 => assert_eq!(*result, Some(Err(7))),
            _ => assert_eq!(*result, None),
        }
    }
}

#[test]
fn an_untaken_or_failed_index_refuses_the_catalog_replacement() {
    let completed = |result: &Result<usize, usize>| result.is_ok();
    assert!(every_taken_and::<Result<usize, usize>>(&[], completed));
    assert!(every_taken_and(&[Some(Ok(0)), Some(Ok(1))], completed));
    assert!(!every_taken_and(&[Some(Ok(0)), None], completed));
    assert!(!every_taken_and(&[Some(Ok(0)), Some(Err(1))], completed));
}

/// With several workers, a second synchronization starts while the first is
/// still in flight; with one worker none ever does.
#[test]
fn several_workers_overlap_independent_synchronizations() {
    let overlapped = |workers| {
        let in_flight = AtomicUsize::new(0);
        let most = AtomicUsize::new(0);
        let barrier_slots = AtomicUsize::new(0);
        let barrier = Barrier::new(2);
        take_in_canonical_order(
            4,
            workers,
            |_| {
                let now = in_flight.fetch_add(1, Ordering::AcqRel) + 1;
                most.fetch_max(now, Ordering::AcqRel);
                if workers > 1 && barrier_slots.fetch_add(1, Ordering::AcqRel) < 2 {
                    barrier.wait();
                    let peak = in_flight.load(Ordering::Acquire);
                    most.fetch_max(peak, Ordering::AcqRel);
                }
                in_flight.fetch_sub(1, Ordering::AcqRel);
            },
            |_| false,
            |_| false,
            || {},
        );
        most.load(Ordering::Acquire)
    };
    assert!(overlapped(4) > 1);
    assert_eq!(overlapped(1), 1);
}

#[test]
fn capacity_worker_bound_respects_every_configured_work_dimension() {
    assert_eq!(
        capacity_worker_bound(PhysicalWorkCapacity::default(), 256),
        WORKERS
    );
    let one_command = PhysicalWorkCapacity::new(1, 1, 64, 256, 1 << 20).unwrap();
    assert_eq!(capacity_worker_bound(one_command, 256), 1);
    let two_commands = PhysicalWorkCapacity::new(2, 1, 64, 256, 1 << 20).unwrap();
    assert_eq!(capacity_worker_bound(two_commands, 256), 1);
    let five_commands = PhysicalWorkCapacity::new(5, 1, 64, 256, 1 << 20).unwrap();
    assert_eq!(capacity_worker_bound(five_commands, 256), 4);
    let three_permits = PhysicalWorkCapacity::new(64, 1, 64, 256, 1 << 20)
        .unwrap()
        .with_dispatch_permits(3)
        .unwrap();
    assert_eq!(capacity_worker_bound(three_permits, 256), 3);
    let two_members = PhysicalWorkCapacity::new(64, 1, 2, 256, 1 << 20).unwrap();
    assert_eq!(capacity_worker_bound(two_members, 256), 2);
    let byte_capped = PhysicalWorkCapacity::new(64, 1, 64, 200, 512).unwrap();
    assert_eq!(capacity_worker_bound(byte_capped, 200), 2);
    assert_eq!(capacity_worker_bound(byte_capped, 1_024), 1);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SimulatedDenial {
    Deferred,
    Fatal,
}

#[test]
fn helper_pre_effect_deferral_retreats_and_caller_finishes_serially() {
    let in_flight = AtomicUsize::new(0);
    let deferrals = AtomicUsize::new(0);
    let drain_hooks = AtomicUsize::new(0);
    let barrier_slots = AtomicUsize::new(0);
    let barrier = Barrier::new(2);
    let results = take_in_canonical_order(
        12,
        4,
        |index| {
            let concurrent = in_flight.fetch_add(1, Ordering::AcqRel) + 1;
            let forced_overlap = barrier_slots.fetch_add(1, Ordering::AcqRel) < 2;
            if forced_overlap {
                barrier.wait();
            }
            let observed = in_flight.load(Ordering::Acquire).max(concurrent);
            let outcome = if observed > 1 {
                deferrals.fetch_add(1, Ordering::AcqRel);
                Err(SimulatedDenial::Deferred)
            } else {
                Ok(index)
            };
            in_flight.fetch_sub(1, Ordering::AcqRel);
            outcome
        },
        Result::is_err,
        |result| matches!(result, Err(SimulatedDenial::Deferred)),
        || {
            assert_eq!(in_flight.load(Ordering::Acquire), 0);
            drain_hooks.fetch_add(1, Ordering::AcqRel);
        },
    );
    assert!(deferrals.load(Ordering::Acquire) > 0);
    assert_eq!(drain_hooks.load(Ordering::Acquire), 1);
    assert_eq!(
        results,
        (0..12).map(|index| Some(Ok(index))).collect::<Vec<_>>()
    );
    assert!(every_taken_and(&results, Result::is_ok));

    // A persistent deferral fails closed once retried serially on the sole caller.
    let persistent_hooks = AtomicUsize::new(0);
    let persistent = take_in_canonical_order(
        6,
        4,
        |index| {
            if index == 3 {
                Err(SimulatedDenial::Deferred)
            } else {
                Ok(index)
            }
        },
        Result::is_err,
        |result| matches!(result, Err(SimulatedDenial::Deferred)),
        || {
            persistent_hooks.fetch_add(1, Ordering::AcqRel);
        },
    );
    assert_eq!(persistent_hooks.load(Ordering::Acquire), 1);
    assert_eq!(persistent[3], Some(Err(SimulatedDenial::Deferred)));
    assert!(!every_taken_and(&persistent, Result::is_ok));
    assert!(persistent[..=3].iter().all(Option::is_some));

    // A deferral at an earlier index paired with a fatal failure later never
    // leaves a None hole before the first recorded failure.
    let fatal_barrier = Barrier::new(2);
    let mixed_slots = AtomicUsize::new(0);
    let mixed = take_in_canonical_order(
        8,
        4,
        |index| {
            if mixed_slots.fetch_add(1, Ordering::AcqRel) < 2 {
                fatal_barrier.wait();
            }
            match index {
                0 => Err(SimulatedDenial::Deferred),
                1 => Err(SimulatedDenial::Fatal),
                _ => Ok(index),
            }
        },
        Result::is_err,
        |result| matches!(result, Err(SimulatedDenial::Deferred)),
        || {},
    );
    assert!(!every_taken_and(&mixed, Result::is_ok));
    let first_failure = mixed
        .iter()
        .position(|slot| slot.as_ref().is_some_and(Result::is_err))
        .expect("fatal failure recorded");
    assert!(
        mixed[..=first_failure].iter().all(Option::is_some),
        "no None slot may precede the first failure: {mixed:?}"
    );
}

#[test]
fn bounded_work_capacity_publishes_multi_artifact_root_without_revoking_health() {
    let root = tempfile::tempdir().expect("create bounded work-capacity tempdir");
    let runtime = PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root.path())
            .expect("admit runtime root"),
    )
    .expect("admit physical store");
    let TransitionOutcome::Success(media) = runtime
        .try_admit_filesystem_media(FilesystemMediaAdmission::production(
            FilesystemAccessPosture::CoordinatedServiceAccount,
        ))
        .into_raw()
    else {
        panic!("filesystem media admission must succeed");
    };
    let basis = media
        .physical_durability_admission_basis()
        .expect("durability basis");
    let TransitionOutcome::Success(durability) = PhysicalDurabilityDeclaration::builder()
        .group_commit(
            GroupCommitLimit::new(NonZeroU32::new(8).unwrap()),
            GroupCommitDelay::new(NonZeroU64::new(1).unwrap()),
        )
        .wal(PhysicalWalPolicy::segmented(
            WalSegmentByteLimit::new(NonZeroU64::new(512 * 1024).unwrap()),
            WalSegmentInventoryLimit::new(NonZeroU32::new(16).unwrap()),
        ))
        .idempotency(PhysicalIdempotencyPolicy::new(
            IdempotencyRetentionGenerations::new(NonZeroU64::new(8).unwrap()),
            PendingUnresolvedMutationLimit::new(NonZeroU32::new(64).unwrap()),
            LiveIdempotencyBindingLimit::new(NonZeroU32::new(256).unwrap()),
        ))
        .checkpoint(PhysicalCheckpointPolicy::fuzzy(
            CheckpointMemoryLimit::new(NonZeroU64::new(512 * 1024).unwrap()),
            RetainedWalTailLimit::new(NonZeroU64::new(16 * 1024 * 1024).unwrap()),
        ))
        .admit(basis)
        .into_raw()
    else {
        panic!("durability admission must succeed");
    };
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder()
            .admit()
            .expect("format"),
    );
    let placement = PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(4).unwrap())
        .extent_threshold(RecordByteLimit::new(8_192).unwrap())
        .admit(format)
        .expect("placement");
    let access = PhysicalRecordAccessPolicy::builder()
        .admit(format)
        .expect("access");
    let bounded_capacity =
        PhysicalWorkCapacity::new(2, 1, 2, 1 << 20, 2 << 20).expect("bounded capacity");
    let work_profile = PhysicalWorkProfileDeclaration::default().with_capacity(bounded_capacity);
    let TransitionOutcome::Success(serving) = media
        .initialize_record_store(
            PhysicalRecordInitialization::new(format, placement, access, durability)
                .with_physical_work_profile(work_profile),
        )
        .into_raw()
    else {
        panic!("bounded-capacity record store initialization must succeed");
    };

    let commit = |seed: u8, payload_bytes: usize| {
        let submission = serving.record_submission();
        let key = submission
            .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new([seed; 32]))
            .expect("issue idempotency key");
        let batch = RecordAppendBatch::try_from_iter([vec![seed; payload_bytes]]).expect("batch");
        let request = PhysicalMutationRequest::platform_durable(
            key,
            PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
        );
        let TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prepared)) =
            submission
                .prepare_durable_append(batch, placement, request)
                .into_raw()
        else {
            panic!("mutation {seed} must prepare while serving is healthy");
        };
        assert!(
            matches!(
                prepared.start().wait(),
                PhysicalMutationOutcome::Completed(_)
            ),
            "mutation {seed} must complete under bounded work capacity"
        );
    };

    for seed in 1..=6u8 {
        commit(seed, 12_000);
    }
    let checkpoint = PhysicalCheckpointRequest::fuzzy(
        PhysicalCheckpointIdempotencyKey::new([0xC0; 32]),
        PhysicalCheckpointDeadline::after_milliseconds(30_000).unwrap(),
    );
    let TransitionOutcome::Success(handle) = serving.checkpoints().start(checkpoint).into_raw()
    else {
        panic!("checkpoint admission must succeed");
    };
    assert!(matches!(
        handle.wait(),
        PhysicalCheckpointOutcome::Completed(_)
    ));
    // Serving health remains intact for subsequent durable commits.
    commit(7, 12_000);
}
