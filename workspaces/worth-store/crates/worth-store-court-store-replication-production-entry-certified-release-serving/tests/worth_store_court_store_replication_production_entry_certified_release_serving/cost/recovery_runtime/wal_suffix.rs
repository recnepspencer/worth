use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicUsize, Ordering};

use tracking_allocator::{
    AllocationGroupId, AllocationGroupToken, AllocationRegistry, AllocationTracker,
};
use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::*;
use worth_store_recovery_runtime::{
    PhysicalRecoveryOutcome, PhysicalRecoveryStaticConfiguration, WorthStoreRecovery,
};
use worth_store_testkit_recovery_runtime::production_entry::certified_release_serving::recovery_request;

const MIB: u64 = 1 << 20;
const WAL_SEGMENT: u64 = 16 * MIB;

#[test]
fn cold_wal_suffix_reopen_scales_by_members_and_replaces_the_catalog_once() {
    AllocationRegistry::set_global_tracker(RecoveryAllocations).unwrap();
    AllocationRegistry::enable_tracking();
    let small = recover(100, None);
    let large = recover(1_000, None);
    eprintln!("100 commits: {small:?}; 1,000 commits: {large:?}");
    assert!(
        small.allocations > 100,
        "allocator observes the production reopen"
    );
    assert!(
        large.allocations <= 12 * small.allocations,
        "{small:?} -> {large:?}"
    );
    assert!(large.bytes <= 12 * small.bytes, "{small:?} -> {large:?}");
    assert!(large.steps <= 12 * small.steps, "{small:?} -> {large:?}");
}

#[test]
fn seeded_crashes_publish_the_acknowledged_wal_suffix_once() {
    for seed in 0_u64..256 {
        let bits = seed.wrapping_add(1).wrapping_mul(0x9e3779b97f4a7c15);
        recover(2 + ((bits ^ (bits >> 27)) % 3), Some(seed));
    }
}

#[derive(Debug)]
struct Work {
    allocations: usize,
    bytes: usize,
    steps: u64,
}

static GROUP: AtomicUsize = AtomicUsize::new(0);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

struct RecoveryAllocations;

impl AllocationTracker for RecoveryAllocations {
    fn allocated(&self, _: usize, size: usize, _: usize, group: AllocationGroupId) {
        if group.as_usize().get() == GROUP.load(Ordering::Relaxed) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(size, Ordering::Relaxed);
        }
    }

    fn deallocated(
        &self,
        _: usize,
        _: usize,
        _: usize,
        _: AllocationGroupId,
        _: AllocationGroupId,
    ) {
    }
}

fn recover(count: u64, trace_seed: Option<u64>) -> Work {
    let location = tempfile::tempdir().unwrap();
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    let residency = residency(format);
    let durability = durability();
    let (serving, placement) = initialize(location.path(), format, residency, durability.clone());
    let manifest_count = || {
        std::fs::read_dir(location.path().join("families/records/roots"))
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_str()
                    .and_then(|name| name.strip_prefix("root-"))
                    .and_then(|name| name.strip_suffix(".manifest"))
                    .is_some_and(|generation| generation.len() == 16)
            })
            .count()
    };
    let published_before = manifest_count();
    assert!(published_before > 0);
    let mut last = 0;
    for index in 0..count {
        last = append(&serving, placement, index)
            .completed_breadth()
            .current_root_generation();
    }
    // Every group is in the unpublished suffix, including the first.
    assert_eq!(
        manifest_count(),
        published_before,
        "{count} foreground groups stay WAL-first"
    );
    drop(serving);

    let mut limits = recovery_request::declaration(512 * MIB, 65_536);
    limits.staging_bytes = 256 * MIB;
    limits.publication_effects = 4_096;
    let configuration =
        PhysicalRecoveryStaticConfiguration::for_record_format(format.declaration())
            .with_residency_policy(residency)
            .unwrap()
            .with_durability_declaration(durability);
    let mut group = AllocationGroupToken::register().unwrap();
    GROUP.store(group.id().as_usize().get(), Ordering::Relaxed);
    ALLOCATIONS.store(0, Ordering::Relaxed);
    BYTES.store(0, Ordering::Relaxed);
    let guard = group.enter();
    let outcome = WorthStoreRecovery::recover(recovery_request::open(
        location.path(),
        limits,
        configuration,
    ));
    drop(guard);
    GROUP.store(0, Ordering::Relaxed);
    let PhysicalRecoveryOutcome::Recovered(handoff) = outcome else {
        panic!(
            "cold recovery of {count} groups failed: {}",
            format!("{outcome:?}")
                .chars()
                .take(1200)
                .collect::<String>()
        );
    };
    assert_eq!(manifest_count(), published_before + 1);
    let discovery = handoff.discovery_counters();
    assert_eq!(discovery.valid_wal_frames, count);
    assert_eq!(
        handoff.publication_expectation().source_generation() + count,
        last
    );
    assert_eq!(handoff.publication_expectation().staging_generation(), last);
    assert_eq!(
        handoff
            .publication_counters()
            .root_protocol_replacements_performed,
        1
    );
    if let Some(seed) = trace_seed {
        let replayed = handoff.publication_expectation().staging_generation()
            - handoff.publication_expectation().source_generation();
        let replacements = handoff
            .publication_counters()
            .root_protocol_replacements_performed;
        record_trace(seed, discovery.valid_wal_frames, replayed, replacements);
    }
    Work {
        allocations: ALLOCATIONS.load(Ordering::Relaxed),
        bytes: BYTES.load(Ordering::Relaxed),
        steps: discovery.wal_integrity_attempts
            + handoff.planning_counters().redo_targets()
            + handoff.staging_counters().commands_settled,
    }
}

fn record_trace(seed: u64, durable: u64, replayed: u64, replacements: u64) {
    let Some(directory) = std::env::var_os("WORTH_STORE_WAL_RECOVERY_ITF_DIR") else {
        return;
    };
    let trace = serde_json::json!({
        "vars": ["durable", "replayed", "catalogWrites"],
        "states": [
            {"durable": {"#bigint": durable.to_string()}, "replayed": {"#bigint": "0"}, "catalogWrites": {"#bigint": "0"}},
            {"durable": {"#bigint": durable.to_string()}, "replayed": {"#bigint": replayed.to_string()},
             "catalogWrites": {"#bigint": replacements.to_string()}},
        ],
    });
    std::fs::write(
        std::path::Path::new(&directory).join(format!("wal-{seed:03}.itf.json")),
        serde_json::to_vec(&trace).unwrap(),
    )
    .unwrap();
}

fn append(
    serving: &ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
    index: u64,
) -> CompletedPhysicalMutation {
    let mut material = [0x5a; 32];
    material[..8].copy_from_slice(&index.to_le_bytes());
    let submission = serving.record_submission();
    let key = submission
        .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new(material))
        .unwrap();
    let request = PhysicalMutationRequest::platform_durable(
        key,
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    );
    // Give each commit a fixed-size extent. Appending tiny records into the
    // same inline page would increase the number of WAL-carried inherited
    // placements per commit as the page fills.
    let mut payload = vec![0x5a; 20 * 1024];
    payload[..8].copy_from_slice(&index.to_le_bytes());
    let batch = RecordAppendBatch::try_from_iter([payload]).unwrap();
    let TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prepared)) =
        submission
            .prepare_durable_append(batch, placement, request)
            .into_raw()
    else {
        panic!("fresh append {index} must prepare")
    };
    let PhysicalMutationOutcome::Completed(completed) = prepared.execute() else {
        panic!("fresh append {index} must settle");
    };
    completed
}

fn initialize(
    root: &std::path::Path,
    format: AdmittedPhysicalRecordFormat,
    residency: AdmittedPhysicalRecordResidencyPolicy,
    durability: ConfiguredPhysicalDurabilityDeclaration,
) -> (ServingPhysicalRuntime, AdmittedRecordPlacementPolicy) {
    let runtime = PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root).unwrap(),
    )
    .unwrap();
    let TransitionOutcome::Success(media) = runtime
        .try_admit_filesystem_media(FilesystemMediaAdmission::production(
            FilesystemAccessPosture::CoordinatedServiceAccount,
        ))
        .into_raw()
    else {
        panic!("fresh filesystem media")
    };
    let TransitionOutcome::Success(durability) = durability
        .admit(media.physical_durability_admission_basis().unwrap())
        .into_raw()
    else {
        panic!("declared durability")
    };
    let access = PhysicalRecordAccessPolicy::builder().admit(format).unwrap();
    let placement = PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap();
    let initialization = PhysicalRecordInitialization::new(format, placement, access, durability)
        .with_residency_policy(residency);
    let TransitionOutcome::Success(serving) =
        media.initialize_record_store(initialization).into_raw()
    else {
        panic!("fresh Store")
    };
    (serving, placement)
}

fn durability() -> ConfiguredPhysicalDurabilityDeclaration {
    PhysicalDurabilityDeclaration::builder()
        .group_commit(
            GroupCommitLimit::new(count(1)),
            GroupCommitDelay::new(bytes(1)),
        )
        .wal(PhysicalWalPolicy::segmented(
            WalSegmentByteLimit::new(bytes(WAL_SEGMENT)),
            WalSegmentInventoryLimit::new(count(64)),
        ))
        .idempotency(PhysicalIdempotencyPolicy::new(
            IdempotencyRetentionGenerations::new(bytes(4)),
            PendingUnresolvedMutationLimit::new(count(1_024)),
            LiveIdempotencyBindingLimit::new(count(4_096)),
        ))
        .checkpoint(PhysicalCheckpointPolicy::fuzzy(
            CheckpointMemoryLimit::new(bytes(512 * MIB)),
            RetainedWalTailLimit::new(bytes(256 * MIB)),
        ))
}

fn residency(format: AdmittedPhysicalRecordFormat) -> AdmittedPhysicalRecordResidencyPolicy {
    use PhysicalOperationAllocationScope as Scope;
    use PhysicalSpeculativeWorkKind as Speculation;
    let mut policy = PhysicalRecordResidencyPolicy::builder()
        .total_bytes(bytes(1_536 * MIB))
        .resident_bytes(bytes(512 * MIB))
        .metadata_bytes(bytes(64 * MIB))
        .frame_entries(count(32_768))
        .pinned_frames(count(24_576))
        .pin_leases(count(24_576))
        .dirty_frames(count(24_576))
        .dirty_replacement_bytes(bytes(128 * MIB))
        .operation_bytes(bytes(640 * MIB))
        .progress_headroom_bytes(64 * 1_024);
    for scope in [
        Scope::ForegroundRead,
        Scope::ForegroundWrite,
        Scope::Recovery,
        Scope::Scrub,
        Scope::Maintenance,
        Scope::Verification,
        Scope::Blob,
    ] {
        policy = policy.scope_bytes(scope, bytes(512 * MIB));
    }
    for kind in [
        Speculation::Prefetch,
        Speculation::ReadAhead,
        Speculation::WriteBehind,
    ] {
        policy = policy.speculative_frames(kind, count(64));
    }
    policy.admit(format).into_result().unwrap()
}

fn count(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}
fn bytes(n: u64) -> NonZeroU64 {
    NonZeroU64::new(n).unwrap()
}
