pub(crate) use {worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::IndependentRetiredKind, worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::IndependentRetirementAction, worth_store::physical_runtime::PhysicalMutationIdempotencyMaterial, worth_store::physical_runtime::PhysicalRetirementDenial, crate::store_durability_fixtures::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::arena_retirement, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::completed, worth_store_testkit_store::physical_record_journeys::configuration, worth_store_testkit_store::physical_record_journeys::manifest_fixture::current_extent_route, crate::store_durability_fixtures::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::evacuation, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::prepare, worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::produced_retirement_payloads, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::request};
pub(crate) use {std::path::Path, std::path::PathBuf, std::process::Command, std::process::Stdio, std::thread, std::time::Duration, std::time::Instant};
pub(crate) use {worth_store::physical_runtime::ArenaEvacuationThreshold, worth_store::physical_runtime::ExtentArenaCapacity, worth_store::physical_runtime::PhysicalArenaEvacuationPreparationOutcome, worth_store::physical_runtime::PhysicalExtentCopyPhase, worth_store::physical_runtime::PhysicalRecordInitialization, worth_store::physical_runtime::PhysicalRecordPlacementPolicy};
pub(crate) use {worth_store_physical_format::RecordArtifactFile};

pub(crate) const CHILD: &str = "process::store::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::arena_retirement_crash::arena_retirement_child";
pub(crate) const MARKER: &str = "C11_ARENA_RETIRE_MARKER";
pub(crate) const SEAM: &str = "C11_ARENA_RETIRE_SEAM";
pub(crate) const SMALL_WAL: &str = "C11_ARENA_RETIRE_SMALL_WAL";

pub(crate) fn small_wal_policy() -> worth_store::physical_runtime::PhysicalWalPolicy {
    use {std::num::NonZeroU32, std::num::NonZeroU64};
    use {
        worth_store::physical_runtime::PhysicalWalPolicy,
        worth_store::physical_runtime::WalSegmentByteLimit,
        worth_store::physical_runtime::WalSegmentInventoryLimit,
    };
    PhysicalWalPolicy::segmented(
        WalSegmentByteLimit::new(NonZeroU64::new(128 << 10).unwrap()),
        WalSegmentInventoryLimit::new(NonZeroU32::new(1024).unwrap()),
    )
}

pub(crate) fn copied_record(root: &Path) -> worth_store_physical_format::PersistedRecordIdentity {
    use worth_store_physical_format::{
        decode_extent_chunk, DurableExtentManifest, ExtentArenaFrameLayout, ExtentChunkFrame,
        EXTENT_ARENA_MANIFEST_FRAME_BYTES,
    };
    use worth_store_testkit_store::{
        durability_admission::independent_wal_oracle::copy_intent::produced_copy_intents,
        physical_record_journeys::{
            durability_admission::managed_mutation::extent_record_rewrite::extent_frame_fixture::arena_range_bytes,
            manifest_fixture::IndependentExtentRoute,
        },
    };

    let intents = produced_copy_intents(root);
    assert_eq!(intents.len(), 1);
    let intent = intents[0];
    let [arena, offset, length] = intent.destination;
    let route = IndependentExtentRoute {
        arena,
        offset,
        length,
        extent: intent.extent,
        generation: intent.destination_generation,
    };
    let bytes = arena_range_bytes(root, route);
    let (manifest, manifest_format) =
        DurableExtentManifest::decode(&bytes[..EXTENT_ARENA_MANIFEST_FRAME_BYTES]).unwrap();
    assert_eq!(manifest.logical_bytes(), intent.payload_bytes);
    assert_eq!(current_extent_route(root, manifest.record()), route);
    let layout = ExtentArenaFrameLayout::new(manifest_format, manifest.alignment()).unwrap();
    for ordinal in 1..=manifest.chunk_count() {
        let chunk = ExtentChunkFrame::of(manifest, layout, ordinal).unwrap();
        let start = chunk.offset() as usize;
        let end = start + chunk.length() as usize;
        let (payload, _) = decode_extent_chunk(&bytes[start..end], chunk.coordinate()).unwrap();
        assert_eq!(payload.len(), chunk.payload_bytes() as usize);
        assert!(payload.iter().all(|&byte| byte == 61));
    }
    manifest.record()
}

pub(crate) fn kill_at_seam(directory: &Path, seam: u8) {
    kill_at_seam_with_policy(directory, seam, false);
}

pub(crate) fn kill_at_seam_with_policy(directory: &Path, seam: u8, small_wal: bool) {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", CHILD, "--ignored", "--nocapture"])
        .env(MARKER, directory)
        .env(SEAM, seam.to_string())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if small_wal {
        child.env(SMALL_WAL, "1");
    }
    let mut child = child.spawn().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !directory.join("reached").exists() {
        if child.try_wait().unwrap().is_some() || std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let output = child.wait_with_output().unwrap();
            panic!(
                "seam {seam} not reached: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
}

pub(crate) fn arena_file(root: &Path) -> PathBuf {
    root.join("families/records/arenas")
        .join(worth_store_physical_format::RecordArtifactFile::ExtentArena { arena: 1 }.file_name())
}
