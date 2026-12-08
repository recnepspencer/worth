pub(crate) use {worth_store::physical_runtime::PhysicalMutationIdempotencyMaterial, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::completed, worth_store_testkit_store::physical_record_journeys::configuration, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::prepare, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::request, worth_store_testkit_store::physical_record_journeys::serving_from_initialization};
pub(crate) use {std::path::Path, std::path::PathBuf, std::process::Command, std::process::Stdio, std::thread, std::time::Duration, std::time::Instant};
pub(crate) use {worth_store::physical_runtime::PhysicalExtentCopyPhase};

pub(crate) const CHILD: &str = "process::store::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::arena_copy_crash::copy_bytes_before_final_child";
pub(crate) const DIRECTORY: &str = "C11_COPY_CRASH_DIRECTORY";
pub(crate) const SEAM: &str = "C11_COPY_CRASH_SEAM";

pub(crate) fn verify_killed_copy(seam: &str) {
    use worth_store_testkit_store::durability_admission::independent_wal_oracle::copy_intent::produced_copy_intents;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("store");
    kill_after_copy_bytes(directory.path(), seam);
    assert_eq!(
        std::fs::read(root.join("families/records/bootstrap.catalog")).unwrap(),
        std::fs::read(directory.path().join("baseline-catalog")).unwrap(),
        "copy destination has no published selector/root at this seam"
    );
    let intents = produced_copy_intents(&root);
    assert_eq!(
        intents.len(),
        1,
        "one authentic copy intent survives process kill"
    );
    let intent = intents[0];
    assert_ne!(intent.source[0], intent.destination[0]);
    assert_eq!(
        intent.destination[1], 0,
        "new arena is an unpublished reservation"
    );
    let data =
        crate::store_durability_fixtures::durability_admission::managed_mutation::extent_record_rewrite::arena_inspection::recover_dry_run(&root);
    assert_eq!(data["arena_ranges"]["selected_extents"], 1);
    assert_eq!(data["arena_ranges"]["arenas_checked"], 1);
    assert_staged_destination(&root, intent, seam == "ready");
    let serving = worth_store_testkit_store::physical_record_journeys::serving_from_open(&root);
    assert!(
        serving.certification_holds_recovered_copy_destination(
            intent.destination[0],
            intent.destination[1],
            intent.destination[2]
        ),
        "fresh reopen retains the exact WAL-destined private range before allocator exposure"
    );
    assert!(
        serving.observed_non_authoritative_residue(),
        "unpublished staged bytes still require the separate C8 recovery pass"
    );
    assert!(
        !serving.physical_recovery_evidence_damaged(),
        "a valid WAL-held staging range is not physical damage"
    );
    serving.close();
}

fn assert_staged_destination(
    root: &Path,
    intent: worth_store_testkit_store::durability_admission::independent_wal_oracle::copy_intent::IndependentCopyIntent,
    ready: bool,
) {
    use worth_store_physical_format::{
        decode_extent_chunk, DurableExtentManifest, ExtentArenaFrameLayout, ExtentChunkFrame,
        PhysicalGeneration, PhysicalGenerationAuthority, EXTENT_ARENA_MANIFEST_FRAME_BYTES,
    };
    use worth_store_testkit_store::physical_record_journeys::{
        durability_admission::managed_mutation::extent_record_rewrite::extent_frame_fixture::arena_range_bytes,
        manifest_fixture::{current_extent_route, IndependentExtentRoute},
    };

    let route = |[arena, offset, length]: [u64; 3], generation| IndependentExtentRoute {
        arena,
        offset,
        length,
        extent: intent.extent,
        generation,
    };
    let source = route(intent.source, intent.source_generation);
    let bytes = arena_range_bytes(root, source);
    let (source_manifest, format) =
        DurableExtentManifest::decode(&bytes[..EXTENT_ARENA_MANIFEST_FRAME_BYTES]).unwrap();
    assert_eq!(current_extent_route(root, source_manifest.record()), source);

    let destination = arena_range_bytes(
        root,
        route(intent.destination, intent.destination_generation),
    );
    let expected = DurableExtentManifest::new(
        format,
        source_manifest.record(),
        PhysicalGenerationAuthority::for_canonical_physical_format()
            .record_extent_cell(source_manifest.extent())
            .with_extent_generation(
                PhysicalGeneration::from_raw(intent.destination_generation).unwrap(),
            ),
        intent.payload_bytes,
        source_manifest.maximum_frame_bytes(),
        source_manifest.chunk_count(),
        source_manifest.alignment(),
    )
    .unwrap();
    if ready {
        assert_eq!(
            DurableExtentManifest::decode(&destination[..EXTENT_ARENA_MANIFEST_FRAME_BYTES])
                .unwrap(),
            (expected, format),
        );
    }
    let layout = ExtentArenaFrameLayout::new(format, expected.alignment()).unwrap();
    let chunk = ExtentChunkFrame::of(expected, layout, 1).unwrap();
    let start = chunk.offset() as usize;
    let end = start + chunk.length() as usize;
    let (payload, _) = decode_extent_chunk(&destination[start..end], chunk.coordinate()).unwrap();
    assert_eq!(payload.len(), chunk.payload_bytes() as usize);
    assert!(payload.iter().all(|&byte| byte == 73));
}

pub(crate) fn kill_after_copy_bytes(directory: &Path, seam: &str) {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CHILD, "--ignored", "--nocapture"])
        .env(DIRECTORY, directory)
        .env(SEAM, seam)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !directory.join("reached").exists() {
        if child.try_wait().unwrap().is_some() || std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let output = child.wait_with_output().unwrap();
            panic!(
                "copy child failed to reach crash seam: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
}
