pub(crate) use std::path::Path;
pub(crate) use {std::num::NonZeroU32, std::num::NonZeroU64};

pub(crate) use worth_proof::TransitionOutcome;
pub(crate) use worth_store::physical_runtime::PhysicalDeadlineSpan;
pub(crate) use {
    worth_store::physical_runtime::PhysicalCheckpointDeadline,
    worth_store::physical_runtime::PhysicalCheckpointIdempotencyKey,
    worth_store::physical_runtime::PhysicalCheckpointOutcome,
    worth_store::physical_runtime::PhysicalCheckpointRequest,
    worth_store::physical_runtime::PhysicalRecordInitialization,
    worth_store::physical_runtime::PhysicalRecordOpen,
    worth_store::physical_runtime::PhysicalRetirementDenial,
    worth_store::physical_runtime::PhysicalWalPolicy,
    worth_store::physical_runtime::ServingPhysicalRuntime,
    worth_store::physical_runtime::WalSegmentByteLimit,
    worth_store::physical_runtime::WalSegmentInventoryLimit,
};

pub(crate) use {worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::file_retirement_payloads};
pub(crate) use {worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::selected_segment_rewrite::prepare_rewrite};
pub(crate) use {worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::completed, worth_store_testkit_store::physical_record_journeys::configuration, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::prepare};
pub(crate) use {worth_store_testkit_store::physical_record_journeys::retirement_charge_oracle::assert_one_page_released_net_of_wal, worth_store_testkit_store::physical_record_journeys::retirement_charge_oracle::wal_bytes};

pub(crate) const SEGMENT_BYTES: u64 = 35_268;

pub(crate) fn wal_policy() -> PhysicalWalPolicy {
    worth_store::physical_runtime::PhysicalWalPolicy::segmented(
        worth_store::physical_runtime::WalSegmentByteLimit::new(
            std::num::NonZeroU64::new(SEGMENT_BYTES).unwrap(),
        ),
        worth_store::physical_runtime::WalSegmentInventoryLimit::new(
            std::num::NonZeroU32::new(16).unwrap(),
        ),
    )
}

pub(crate) fn open_initialized(root: &Path, wal: PhysicalWalPolicy) -> ServingPhysicalRuntime {
    let (format, placement, access) = configuration();
    let media = worth_store_testkit_store::physical_record_journeys::media(root);
    let durability =
        worth_store_testkit_store::physical_record_journeys::durability_with_wal_policy(
            &media, wal,
        );
    worth_store_testkit_store::physical_record_journeys::success(media.initialize_record_store(
        worth_store::physical_runtime::PhysicalRecordInitialization::new(
            format, placement, access, durability,
        ),
    ))
}

pub(crate) fn open_existing(root: &Path, wal: PhysicalWalPolicy) -> ServingPhysicalRuntime {
    let (format, _, access) = configuration();
    let media = worth_store_testkit_store::physical_record_journeys::media(root);
    let durability =
        worth_store_testkit_store::physical_record_journeys::durability_with_wal_policy(
            &media, wal,
        );
    worth_store_testkit_store::physical_record_journeys::success(media.open_record_store(
        worth_store::physical_runtime::PhysicalRecordOpen::new(format, access, durability),
    ))
}

pub(crate) fn checkpoint(serving: &ServingPhysicalRuntime) {
    let request = worth_store::physical_runtime::PhysicalCheckpointRequest::fuzzy(
        worth_store::physical_runtime::PhysicalCheckpointIdempotencyKey::new([41; 32]),
        worth_store::physical_runtime::PhysicalCheckpointDeadline::at(
            worth_store::physical_runtime::PhysicalDeadlineSpan::milliseconds(30_000)
                .expect("deadline is positive"),
        ),
    );
    let handle = match serving.checkpoints().start(request).into_raw() {
        worth_proof::TransitionOutcome::Success(handle) => handle,
        _ => panic!("checkpoint admission did not produce a handle"),
    };
    match handle.wait() {
        worth_store::physical_runtime::PhysicalCheckpointOutcome::Completed(_) => {}
        _ => panic!("checkpoint after WAL rotation must complete"),
    }
}

pub(crate) fn intent_is_behind_the_active_tail(root: &Path) -> bool {
    let names = wal_names(root);
    let Some(newest) = names.last() else {
        return false;
    };
    names.len() > 1 && !file_contains_retirement(newest)
}

pub(crate) fn retirement_wal_files(root: &Path) -> Vec<String> {
    wal_names(root)
        .into_iter()
        .filter(|name| file_contains_retirement(name))
        .collect()
}

pub(crate) fn wal_names(root: &Path) -> Vec<String> {
    let mut names = Vec::new();
    collect_files(&root.join("families").join("wal"), &mut names);
    // Segment ordinals are decimal, so shorter names sort first.
    names.sort_by(|left, right| left.len().cmp(&right.len()).then_with(|| left.cmp(right)));
    names
}

pub(crate) fn collect_files(path: &Path, names: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, names);
        } else {
            names.push(path.to_string_lossy().into_owned());
        }
    }
}

/// Every retirement record in the WAL, oldest segment first.
pub(crate) fn retirement_records(
    root: &Path,
) -> Vec<worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::IndependentRetirementRedo>{
    wal_names(root)
        .iter()
        .flat_map(|name| file_retirement_payloads(std::path::Path::new(name)))
        .collect()
}

/// Per-WAL-segment retirement record counts, invariant to reclaiming older
/// closed segments because each surviving segment is strictly append-only.
pub(crate) fn retirement_record_counts_by_file(
    root: &Path,
) -> std::collections::BTreeMap<String, usize> {
    wal_names(root)
        .into_iter()
        .map(|name| {
            let count = file_retirement_payloads(std::path::Path::new(&name)).len();
            (name, count)
        })
        .collect()
}

/// Every retirement record appended after `before`, across both surviving and
/// newly created WAL segments.
pub(crate) fn retirement_records_since(
    root: &Path,
    before: &std::collections::BTreeMap<String, usize>,
) -> Vec<worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::IndependentRetirementRedo>{
    wal_names(root)
        .iter()
        .flat_map(|name| {
            let already = before.get(name).copied().unwrap_or(0);
            let records = file_retirement_payloads(std::path::Path::new(name));
            assert!(
                records.len() >= already,
                "surviving WAL segment {name} shrunk from {already} to {} retirement records",
                records.len()
            );
            records.into_iter().skip(already)
        })
        .collect()
}

/// The retired generation a record names: family, source root, id, generation.
pub(crate) fn retired_artifact(
    record: &worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::IndependentRetirementRedo,
) -> (u8, u64, u64, u64) {
    use worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::IndependentRetiredKind as Kind;
    let family = match record.kind {
        Kind::Segment => 0,
        Kind::Extent => 1,
        Kind::Arena => 2,
    };
    (
        family,
        record.source_root,
        record.artifact_id,
        record.generation,
    )
}

pub(crate) fn file_contains_retirement(path: &str) -> bool {
    !file_retirement_payloads(std::path::Path::new(path)).is_empty()
}
