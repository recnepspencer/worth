use crate::process::application::wal_first_commits::{payload, placement};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Barrier;
use std::time::Instant;
use worth_store_ordered_journal::facade::{
    OrderedJournalName, OrderedJournalRegistry, WalGroupCommitPolicy,
};

use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::*;

const OPERATIONS: u64 = 48;
const JOURNALS: [&str; 8] = [
    "court.writer-0",
    "court.writer-1",
    "court.writer-2",
    "court.writer-3",
    "court.writer-4",
    "court.writer-5",
    "court.writer-6",
    "court.writer-7",
];

/// Run explicitly in release so full syncs reach the OS.
#[test]
#[ignore = "durable performance comparison"]
fn concurrent_writers_8() {
    assert!(
        !cfg!(debug_assertions),
        "run the durable probe with --release"
    );
    for round in 0..3 {
        let mut policies = [
            ("ungrouped", WalGroupCommitPolicy::UNGROUPED),
            ("grouped", WalGroupCommitPolicy::default()),
        ];
        if round % 2 != 0 {
            policies.reverse();
        }
        for writers in [1, 8] {
            for (name, policy) in policies {
                measure(round, writers, name, policy);
            }
        }
    }
}

fn measure(round: usize, writers: usize, name: &str, policy: WalGroupCommitPolicy) {
    let dir = tempfile::tempdir().unwrap();
    let serving = open_store(dir.path());
    serving.set_wal_group_commit_policy(policy);
    for writer in 0..writers {
        publish(&serving, writer, 1);
    }
    let observer = serving.media_counter_observer();
    let before = observer.snapshot().full_syncs();
    let start = Barrier::new(writers + 1);
    let (elapsed, mut samples) = std::thread::scope(|threads| {
        let handles: Vec<_> = (0..writers)
            .map(|writer| {
                let (serving, start) = (&serving, &start);
                threads.spawn(move || {
                    let mut samples = Vec::new();
                    start.wait();
                    for position in 2..=OPERATIONS + 1 {
                        let single_start = (writers == 1).then(Instant::now);
                        publish(serving, writer, position);
                        if let Some(single_start) = single_start {
                            samples.push(single_start.elapsed());
                        }
                    }
                    samples
                })
            })
            .collect();
        let begin = Instant::now();
        start.wait();
        let mut samples = Vec::new();
        for handle in handles {
            samples.extend(handle.join().unwrap());
        }
        (begin.elapsed(), samples)
    });
    let commits = writers as u64 * OPERATIONS;
    let syncs = observer.snapshot().full_syncs() - before;
    let tps = commits as f64 / elapsed.as_secs_f64();
    samples.sort_unstable();
    let p50_us = samples
        .get(samples.len().saturating_sub(1) / 2)
        .map(|duration| duration.as_secs_f64() * 1e6);
    println!(
        "GROUP_COMMIT {}",
        serde_json::json!({
            "round": round, "writers": writers, "policy": name,
            "commits": commits, "full_syncs": syncs, "tps": tps, "p50_us": p50_us,
        })
    );
    if writers == 8 && name == "grouped" {
        assert!(syncs * 3 <= commits, "{syncs}/{commits} full syncs");
    }
    for journal in JOURNALS.into_iter().take(writers) {
        let head = serving
            .ordered_journal(OrderedJournalName::new(journal).unwrap())
            .unwrap()
            .head()
            .unwrap()
            .unwrap();
        assert_eq!(head.position(), OPERATIONS + 1);
    }
    let _closed = serving.close();
}

pub(crate) fn publish(serving: &ServingPhysicalRuntime, writer: usize, position: u64) {
    let mut bundle = serving.ordered_journal_bundle();
    bundle
        .stage(
            OrderedJournalName::new(JOURNALS[writer]).unwrap(),
            OrderedJournalPublication::new(
                position,
                payload((position as u8).wrapping_add(writer as u8), 96),
                placement(),
                PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
            ),
        )
        .unwrap();
    let result = bundle.publish_after_writer().unwrap();
    assert_eq!(
        result.achieved_durability(),
        Some(AchievedDurability::PowerLossDurable)
    );
}

pub(crate) fn open_store(path: &std::path::Path) -> ServingPhysicalRuntime {
    let runtime = PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), path).unwrap(),
    )
    .unwrap();
    let TransitionOutcome::Success(media) = runtime
        .try_admit_filesystem_media(FilesystemMediaAdmission::production(
            FilesystemAccessPosture::CoordinatedServiceAccount,
        ))
        .into_raw()
    else {
        panic!("admit physical media")
    };
    let TransitionOutcome::Success(policy) = PhysicalDurabilityDeclaration::builder()
        .group_commit(
            GroupCommitLimit::new(NonZeroU32::new(32).unwrap()),
            GroupCommitDelay::new(NonZeroU64::MIN),
        )
        .wal(PhysicalWalPolicy::segmented(
            WalSegmentByteLimit::new(NonZeroU64::new(64 << 20).unwrap()),
            WalSegmentInventoryLimit::new(NonZeroU32::new(16).unwrap()),
        ))
        .idempotency(PhysicalIdempotencyPolicy::new(
            IdempotencyRetentionGenerations::new(NonZeroU64::new(4).unwrap()),
            PendingUnresolvedMutationLimit::new(NonZeroU32::new(1024).unwrap()),
            LiveIdempotencyBindingLimit::new(NonZeroU32::new(4096).unwrap()),
        ))
        .checkpoint(PhysicalCheckpointPolicy::fuzzy(
            CheckpointMemoryLimit::new(NonZeroU64::new(64 << 20).unwrap()),
            RetainedWalTailLimit::new(NonZeroU64::new(128 << 20).unwrap()),
        ))
        .admit(media.physical_durability_admission_basis().unwrap())
        .into_raw()
    else {
        panic!("admit physical durability policy")
    };
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    let placement = placement();
    let access = PhysicalRecordAccessPolicy::builder().admit(format).unwrap();
    let initialization = PhysicalRecordInitialization::new(format, placement, access, policy)
        .with_journal_registry(OrderedJournalRegistry::declare(1, &JOURNALS, &[]).unwrap());
    let TransitionOutcome::Success(serving) =
        media.initialize_record_store(initialization).into_raw()
    else {
        panic!("initialize benchmark record Store")
    };
    serving
}
