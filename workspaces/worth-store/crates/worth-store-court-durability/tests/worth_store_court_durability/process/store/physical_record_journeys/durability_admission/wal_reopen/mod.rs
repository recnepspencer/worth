#[allow(unused_imports)]
use worth_store_testkit_store::physical_record_journeys::durability_admission::wal_reopen::*;

use {
    worth_store_testkit_store::physical_record_journeys::configuration,
    worth_store_testkit_store::physical_record_journeys::durability_with_wal_policy,
    worth_store_testkit_store::physical_record_journeys::media,
    worth_store_testkit_store::physical_record_journeys::success,
};

#[test]
fn hostile_wal_inventories_fail_with_the_exact_reopen_denial() {
    for case in [
        worth_store_testkit_store::physical_record_journeys::durability_admission::wal_reopen::HostileInventory::InventoryLimit,
        worth_store_testkit_store::physical_record_journeys::durability_admission::wal_reopen::HostileInventory::NonCanonicalName,
        worth_store_testkit_store::physical_record_journeys::durability_admission::wal_reopen::HostileInventory::EmptySegment,
        worth_store_testkit_store::physical_record_journeys::durability_admission::wal_reopen::HostileInventory::SegmentIdentityMismatch,
        worth_store_testkit_store::physical_record_journeys::durability_admission::wal_reopen::HostileInventory::TornFrame,
        worth_store_testkit_store::physical_record_journeys::durability_admission::wal_reopen::HostileInventory::SealMismatch,
        worth_store_testkit_store::physical_record_journeys::durability_admission::wal_reopen::HostileInventory::SegmentGap,
        worth_store_testkit_store::physical_record_journeys::durability_admission::wal_reopen::HostileInventory::LsnGap,
        worth_store_testkit_store::physical_record_journeys::durability_admission::wal_reopen::HostileInventory::GenerationMismatch,
    ] {
        let parent = tempfile::tempdir().unwrap();
        let store_root = parent.path().join("store");
        build_three_segment_inventory(&store_root);
        case.corrupt(&store_root);
        assert_eq!(
            reopen_failure(&store_root, case.policy()),
            case.expected(),
            "hostile case {case:?} must fail for its exact cause",
        );
    }
}

#[test]
fn trailing_empty_segment_from_interrupted_rotation_is_cleaned_before_reopen() {
    let parent = tempfile::tempdir().unwrap();
    let store_root = parent.path().join("store");
    build_three_segment_inventory_with_limit(&store_root, 4);
    let trailing = segment_path(&store_root, 4, 1);
    std::fs::write(&trailing, []).unwrap();
    let media_owner = media(&store_root);
    let durability = durability_with_wal_policy(&media_owner, wal_policy(SEGMENT_BYTES, 4));
    let (format, _, access) = configuration();

    let serving = match media_owner
        .open_record_store(worth_store::physical_runtime::PhysicalRecordOpen::new(format, access, durability))
        .into_raw()
    {
        worth_proof::TransitionOutcome::Success(serving) => serving,
        worth_proof::TransitionOutcome::Failed(inspection) => match inspection.cause() {
            worth_store::physical_runtime::RecordBootstrapFailure::WorkRuntimeConstruction(
                worth_store::physical_runtime::PhysicalWorkRuntimeConstructionFailure::DurabilityStateReopenRejected(
                    worth_store::physical_runtime::PhysicalDurabilityStateReopenFailure::Wal(failure),
                ),
            ) => panic!("MUTANT_PREDICATE:c7-trailing-empty-wal-cleanup-omitted {failure:?}"),
            other => panic!("MUTANT_PREDICATE:c7-trailing-empty-wal-cleanup-omitted {other:?}"),
        },
        _ => panic!("MUTANT_PREDICATE:c7-trailing-empty-wal-cleanup-omitted"),
    };
    serving.close();
    if trailing.exists() {
        panic!("MUTANT_PREDICATE:c7-trailing-empty-wal-cleanup-omitted");
    }
}

#[test]
fn noncontiguous_empty_tail_is_rejected_without_cleanup() {
    let parent = tempfile::tempdir().unwrap();
    let store_root = parent.path().join("store");
    build_three_segment_inventory_with_limit(&store_root, 4);
    let noncontiguous = segment_path(&store_root, 5, 1);
    std::fs::write(&noncontiguous, []).unwrap();

    assert_eq!(
        reopen_failure(&store_root, wal_policy(SEGMENT_BYTES, 4)),
        worth_store::physical_runtime::PhysicalWalOpenFailure::Topology(
            worth_store_physical_format::wal::WalTopologyDenialKind::NonContiguousSegment
        ),
    );
    assert!(noncontiguous.exists());
}

#[test]
fn oversized_first_segment_is_rejected_before_its_payload_is_read() {
    let empty_parent = tempfile::tempdir().unwrap();
    let empty_root = empty_parent.path().join("store");
    initialize_empty_store(&empty_root);
    let empty_media = media(&empty_root);
    let empty_observer = empty_media.observer();
    let before_empty = empty_observer.media_counters();
    let (format, _, access) = configuration();
    let empty_durability = durability_with_wal_policy(&empty_media, wal_policy(SEGMENT_BYTES, 3));
    success(
        empty_media.open_record_store(worth_store::physical_runtime::PhysicalRecordOpen::new(
            format,
            access,
            empty_durability,
        )),
    )
    .close();
    let empty_reads = empty_observer
        .media_counters()
        .attempts_for(worth_store_physical_backend::MediaOperationRole::PositionedRead)
        - before_empty
            .attempts_for(worth_store_physical_backend::MediaOperationRole::PositionedRead);

    let oversized_parent = tempfile::tempdir().unwrap();
    let oversized_root = oversized_parent.path().join("store");
    build_three_segment_inventory(&oversized_root);
    let first_segment = segment_path(&oversized_root, 1, 1);
    let observed = std::fs::metadata(first_segment).unwrap().len();
    let admitted = observed - 1;
    let oversized_media = media(&oversized_root);
    let oversized_observer = oversized_media.observer();
    let before_oversized = oversized_observer.media_counters();
    let durability = durability_with_wal_policy(&oversized_media, wal_policy(admitted, 3));
    let (format, _, access) = configuration();
    let failure = open_failure_from_media(
        oversized_media,
        worth_store::physical_runtime::PhysicalRecordOpen::new(format, access, durability),
    );
    assert_eq!(
        failure,
        worth_store::physical_runtime::PhysicalWalOpenFailure::SegmentByteLimitExceeded {
            admitted,
            observed
        },
    );
    let oversized_reads = oversized_observer
        .media_counters()
        .attempts_for(worth_store_physical_backend::MediaOperationRole::PositionedRead)
        - before_oversized
            .attempts_for(worth_store_physical_backend::MediaOperationRole::PositionedRead);
    assert_eq!(
        oversized_reads, empty_reads,
        "oversized WAL rejection must add no payload read to ordinary bootstrap I/O",
    );
}

/// SHA-256 of every Store file, keyed by relative path. The media mutation
/// lease (`namespace/mutation.lock`) is excluded: acquiring media mutation
/// ownership rewrites it on every open attempt, before any Store format is
/// read, so it is media ownership state rather than Store content.
fn store_file_digests(
    store_root: &Path,
) -> std::collections::BTreeMap<std::path::PathBuf, [u8; 32]> {
    use sha2::Digest as _;
    let mut digests = std::collections::BTreeMap::new();
    let mut pending = vec![store_root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path != store_root.join("namespace").join("mutation.lock") {
                let digest = sha2::Sha256::digest(std::fs::read(&path).unwrap()).into();
                digests.insert(path.strip_prefix(store_root).unwrap().to_path_buf(), digest);
            }
        }
    }
    digests
}

/// Law 21 on real disk: a segment carrying the retired `WORTHWAL` envelope is
/// refused at reopen as an unsupported store format, before any interrupted-
/// start removal or interrupted-tail truncation, and reopen writes no byte of
/// any Store file. Covers a closed segment (segment 1) and the active segment
/// (segment 3) at both offset 0 and on its second frame after a valid `WRSTWAL1`
/// prefix. Restoring the current `WRSTWAL1` magic reopens the Store.
#[test]
fn retired_wal_envelope_refuses_reopen_typed_and_mutates_no_store_byte() {
    let parent = tempfile::tempdir().unwrap();
    let store_root = parent.path().join("store");
    build_three_segment_inventory(&store_root);

    let expected = worth_store::physical_runtime::PhysicalWalOpenFailure::SegmentInspection(
        worth_store_physical_format::wal::WalArtifactStoreDenial::UnsupportedStoreFormatVersion {
            found: 1,
            supported: worth_store_physical_format::STORE_FORMAT_VERSION,
        },
    );

    let closed_segment = segment_path(&store_root, 1, 1);
    let active_segment = segment_path(&store_root, 3, 1);
    let active_bytes = std::fs::read(&active_segment).unwrap();
    let first_payload_len =
        usize::try_from(u64::from_le_bytes(active_bytes[44..52].try_into().unwrap())).unwrap();
    let second_frame_offset =
        worth_store_physical_format::wal_frame::WAL_FRAME_V1_HEADER_BYTES + first_payload_len;
    assert!(
        second_frame_offset + 8 <= active_bytes.len(),
        "active segment must hold at least two frames to test mixed active tail"
    );

    for (label, segment, offset) in [
        ("closed segment frame 0", &closed_segment, 0usize),
        ("active segment frame 0", &active_segment, 0usize),
        (
            "active segment frame 1 after valid WRSTWAL1 prefix",
            &active_segment,
            second_frame_offset,
        ),
    ] {
        let current = std::fs::read(segment).unwrap();
        assert_eq!(
            &current[offset..offset + 8],
            b"WRSTWAL1",
            "{label}: expected current WRSTWAL1 magic before rewrite"
        );
        let mut retired = current.clone();
        retired[offset..offset + 8].copy_from_slice(b"WORTHWAL");
        std::fs::write(segment, &retired).unwrap();
        let before = store_file_digests(&store_root);

        assert_eq!(
            reopen_failure(&store_root, wal_policy(SEGMENT_BYTES, 3)),
            expected,
            "{label}: retired WORTHWAL envelope must fail typed"
        );
        assert_eq!(
            store_file_digests(&store_root),
            before,
            "{label}: refusal must mutate, truncate, or delete no Store byte"
        );

        std::fs::write(segment, &current).unwrap();
    }

    let media_owner = media(&store_root);
    let durability = durability_with_wal_policy(&media_owner, wal_policy(SEGMENT_BYTES, 3));
    let (format, _, access) = configuration();
    success(
        media_owner.open_record_store(worth_store::physical_runtime::PhysicalRecordOpen::new(
            format, access, durability,
        )),
    )
    .close();
}

#[path = "interrupted_tail/mod.rs"]
pub(crate) mod interrupted_tail;
#[path = "member_denial/mod.rs"]
pub(crate) mod member_denial;
