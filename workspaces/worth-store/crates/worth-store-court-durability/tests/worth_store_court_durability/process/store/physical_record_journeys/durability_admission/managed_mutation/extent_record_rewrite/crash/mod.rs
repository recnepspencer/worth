#[allow(unused_imports)] use crate::store_durability_fixtures::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::crash::*;
use {worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::extent_frame_fixture::arena_file, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::completed, worth_store_testkit_store::physical_record_journeys::configuration, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::extent_frame_fixture::extent_payload, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::prepare, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::prepare_extent_rewrite, worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::produced_retirement_payloads, worth_store_testkit_store::physical_record_journeys::serving_from_initialization};

use crate::store_durability_fixtures::durability_admission::managed_mutation::extent_record_rewrite::arena_inspection::recover_dry_run;
use crate::store_durability_fixtures::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::crash::selected_free_ranges;
use worth_store_physical_format::{
    DurableExtentManifest, DurableRootSelector, EXTENT_ARENA_MANIFEST_FRAME_BYTES,
    ExtentArenaFrameLayout, ExtentChunkFrame,
};
use worth_store_testkit_store::physical_record_journeys::manifest_fixture::read_retained_topology;

#[test]
fn killed_extent_release_repeated_resume_keeps_one_original_intent() {
    let (directory, root) = kill_child(1);
    let original = produced_retirement_payloads(&root);
    for _ in 0..2 {
        std::fs::remove_file(directory.path().join("reached")).unwrap();
        kill_at_existing(directory.path(), 1, true);
        let retained = produced_retirement_payloads(&root);
        assert_eq!(
            retained.len(),
            1,
            "resume must synchronize, not reappend, the intent"
        );
        assert_eq!(retained[0].release_digest, original[0].release_digest);
        assert_eq!(retained[0].release_roots, original[0].release_roots);
    }
    finish_reopened_release(&root);
}

#[test]
fn killed_extent_release_exposes_the_intended_range_only_after_root_publication() {
    for seam in [1, 4] {
        let (_directory, root) = kill_child(seam);
        let records = produced_retirement_payloads(&root);
        assert_eq!(records.len(), 1);
        let intent = records[0];
        assert_eq!(intent.action, IndependentRetirementAction::Intent);
        let [arena, start, length] = intent.arena_range.unwrap();
        let [before, after] = intent.release_roots.unwrap();
        let data = recover_dry_run(&root);
        assert_eq!(
            data["root_generation"],
            if seam == 1 { before } else { after }
        );
        assert_eq!(data["arena_ranges"]["selected_extents"], 1);
        let free_ranges = selected_free_ranges(&root).collect::<Vec<_>>();
        assert_eq!(
            data["arena_ranges"]["free_ranges"],
            free_ranges.len() as u64
        );
        let covers_range = free_ranges.iter().any(|range| {
            range.arena().get() == arena && range.offset() <= start && range.end() >= start + length
        });
        assert_eq!(covers_range, seam == 4, "seam {seam}");
    }
}

#[test]
fn retained_manifest_checks_a_displaced_extent_older_than_the_previous_root() {
    let (_directory, root) = kill_child(0);
    assert!(produced_retirement_payloads(&root).is_empty());
    let previous = std::fs::read(root.join("families/records/root-previous.selector")).unwrap();
    assert!(
        DurableRootSelector::decode(&previous)
            .unwrap()
            .root_generation()
            > 2
    );
    let path = arena_file(&root, 1);
    let mut bytes = std::fs::read(&path).unwrap();
    let (source, format) =
        DurableExtentManifest::decode(&bytes[..EXTENT_ARENA_MANIFEST_FRAME_BYTES]).unwrap();
    assert_eq!(
        current_extent_route(&root, source.record()).generation,
        source.generation() + 1
    );
    let retained = read_retained_topology(&root, format, 2).unwrap();
    assert_eq!(retained.placements().len(), 1);
    assert_eq!(retained.placements()[0].record(), source.record());

    let layout = ExtentArenaFrameLayout::new(format, source.alignment()).unwrap();
    let chunk = ExtentChunkFrame::of(source, layout, 1).unwrap();
    let last_byte = (chunk.offset() + u64::from(chunk.length()) - 1) as usize;
    bytes[last_byte] ^= 1;
    std::fs::write(path, bytes).unwrap();

    let denial = read_retained_topology(&root, format, 2).unwrap_err();
    assert_eq!(
        denial.kind(),
        worth_store_inspect::InspectionDenialKind::DamagedArtifact
    );
    assert_eq!(denial.subject(), "extent_chunk");
    let data = recover_dry_run(&root);
    assert_eq!(data["arena_ranges"]["selected_extents"], 3);
}

#[test]
fn fresh_append_avoids_a_range_still_held_by_displaced_extent_history() {
    let (_directory, root) = kill_child(0);
    assert!(produced_retirement_payloads(&root).is_empty());
    let bytes = std::fs::read(arena_file(&root, 1)).unwrap();
    let (source, format) =
        DurableExtentManifest::decode(&bytes[..EXTENT_ARENA_MANIFEST_FRAME_BYTES]).unwrap();
    let layout = ExtentArenaFrameLayout::new(format, source.alignment()).unwrap();
    let length = layout.allocated_bytes(source.chunk_count()).unwrap();
    assert!(
        selected_free_ranges(&root)
            .all(|range| range.arena().get() != 1 || range.offset() >= length),
        "the held source must remain outside the published free map"
    );

    let serving = worth_store_testkit_store::physical_record_journeys::serving_from_open(&root);
    let (_, placement, _) = configuration();
    let appended = completed(prepare(&serving, placement, [120; 32], &extent_payload()).execute());
    serving.certification_publish_committed_root();
    let route = current_extent_route(&root, appended.persisted_records()[0]);
    assert!(route.arena != 1 || route.offset >= length);
    let current = std::fs::read(arena_file(&root, 1)).unwrap();
    let persisted_bytes = bytes.len().min(length as usize);
    assert_eq!(&current[..persisted_bytes], &bytes[..persisted_bytes]);
    serving.close();
}

#[test]
fn killed_extent_release_resumes_exact_descriptor_before_candidate_and_after_root() {
    for seam in [1, 4] {
        let (directory, root) = kill_child(seam);
        finish_reopened_release(&root);
        drop(directory);
    }
}

#[test]
fn killed_extent_release_converges_a_matching_partial_candidate() {
    let (directory, root) = kill_child(3);
    let intent = produced_retirement_payloads(&root).pop().unwrap();
    let generation = intent.release_roots.unwrap()[1];
    let candidate = root.join(format!(
        "families/records/roots/root-{generation:016x}.manifest"
    ));
    // The process was killed after actual candidate writes. Model an incomplete
    // last write by retaining an exact prefix, never manufacturing candidate bytes.
    std::fs::OpenOptions::new()
        .write(true)
        .open(candidate)
        .unwrap()
        .set_len(173)
        .unwrap();
    finish_reopened_release(&root);
    drop(directory);
}

#[test]
fn killed_extent_release_rejects_conflicting_candidate_without_publishing() {
    let (directory, root) = kill_child(3);
    let intent = produced_retirement_payloads(&root).pop().unwrap();
    let generation = intent.release_roots.unwrap()[1];
    let candidate = root.join(format!(
        "families/records/roots/root-{generation:016x}.manifest"
    ));
    let mut bytes = std::fs::read(&candidate).unwrap();
    bytes[100] ^= 1;
    std::fs::write(&candidate, &bytes).unwrap();
    let catalog = std::fs::read(root.join("families/records/bootstrap.catalog")).unwrap();
    let serving = worth_store_testkit_store::physical_record_journeys::serving_from_open(&root);
    assert!(serving.retire_displaced_segment().is_err());
    assert_eq!(
        std::fs::read(candidate).unwrap(),
        bytes,
        "conflicting candidate must not be overwritten"
    );
    assert_eq!(
        std::fs::read(root.join("families/records/bootstrap.catalog")).unwrap(),
        catalog
    );
    assert!(produced_retirement_payloads(&root)
        .iter()
        .all(|record| record.action == worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::IndependentRetirementAction::Intent));
    assert!(serving.close_plan().execute().requires_inspection());
    drop(directory);
}

/// S7 / `M9`: crash after the durable intent; crash again inside recovery's
/// own resume after `RecoverResumeFreeSpaceRoot` and before
/// `RecoverResumeReclaimComplete`; reopen, settle completion, reallocate the
/// exact range at `g'` and write it; crash once more. Reopen proves the
/// completion settled exactly once, `g'` keeps its bytes, and the range is
/// never free again.
#[test]
fn chained_crash_inside_release_resume_never_double_frees_the_reallocated_range() {
    let (directory, root) = kill_child(1);
    let intent = produced_retirement_payloads(&root);
    assert_eq!(intent.len(), 1);
    let range = intent[0].arena_range.unwrap();
    let candidate = intent[0].release_roots.unwrap()[1];
    std::fs::remove_file(directory.path().join("reached")).unwrap();
    kill_at_existing(directory.path(), 4, true);
    assert_eq!(
        produced_retirement_payloads(&root).len(),
        1,
        "killed before RecoverResumeReclaimComplete"
    );
    let catalog = std::fs::read(root.join("families/records/bootstrap.catalog")).unwrap();
    assert_eq!(
        u64::from_le_bytes(catalog[64..72].try_into().unwrap()),
        candidate,
        "the resumed free-space root is published"
    );
    std::fs::remove_file(directory.path().join("reached")).unwrap();
    let identity = kill_after_reallocation(directory.path());
    let settled = produced_retirement_payloads(&root);
    assert_eq!(settled.len(), 2, "one intent and exactly one completion");
    assert_eq!(settled[1].action, IndependentRetirementAction::Completion);
    let route = current_extent_route(&root, identity);
    assert_eq!(
        [route.arena, route.offset, route.length],
        range,
        "g' reuses the exact range"
    );
    let serving = worth_store_testkit_store::physical_record_journeys::serving_from_open(&root);
    let mut scan = serving
        .records()
        .unwrap()
        .scan(worth_store::physical_runtime::RecordScanRequest::from_start())
        .unwrap();
    let mut scratch = vec![0_u8; 1 << 16];
    let mut reallocated = None;
    while let worth_store::physical_runtime::RecordScanOutcome::Batch(batch) =
        scan.read_next_into(&mut scratch).unwrap()
    {
        reallocated =
            reallocated.or(batch
                .records()
                .iter()
                .map(|row| row.record_id())
                .find(|record| {
                    record.allocation_epoch() == identity.allocation_epoch()
                        && record.ordinal() == identity.ordinal()
                }));
        if batch.is_complete() {
            break;
        }
    }
    let reallocated = reallocated.expect("the reallocated g' record survives the crash");
    assert_eq!(
        read_record(&serving, reallocated),
        vec![REALLOCATED_BYTE; EXTENT_PAYLOAD_BYTES],
        "g' bytes survive the crash"
    );
    assert!(matches!(
        serving.retire_displaced_segment(),
        Ok(()) | Err(PhysicalRetirementDenial::Absent)
    ));
    assert_eq!(
        produced_retirement_payloads(&root).len(),
        2,
        "no second release"
    );
    let (_, placement, _) = configuration();
    let fresh = completed(prepare(&serving, placement, [153; 32], &extent_payload()).execute());
    serving.certification_publish_committed_root(); // routes are read from media
    let fresh = current_extent_route(&root, fresh.persisted_records()[0]);
    assert!(
        fresh.arena != range[0]
            || fresh.offset >= range[1] + range[2]
            || fresh.offset + fresh.length <= range[1],
        "the live g' range is never handed out again"
    );
    serving.close();
    assert_eq!(current_extent_route(&root, identity), route);
    let data = recover_dry_run(&root);
    assert_eq!(data["arena_ranges"]["selected_extents"], 3);
    drop(directory);
}

#[test]
#[ignore = "spawned as a producer and killed at a real release boundary"]
fn extent_release_child() {
    let marker = std::path::PathBuf::from(std::env::var_os(MARKER).unwrap());
    let seam: u8 = std::env::var(SEAM).unwrap().parse().unwrap();
    let root = marker.join("store");
    if std::env::var_os(REALLOCATE).is_some() {
        reallocate_then_park(&marker, &root);
    }
    let serving = if std::env::var_os(RESUME).is_some() {
        worth_store_testkit_store::physical_record_journeys::serving_from_open(&root)
    } else {
        let serving = serving_from_initialization(&root);
        let (_, placement, _) = configuration();
        let append =
            completed(prepare(&serving, placement, [115; 32], &extent_payload()).execute());
        let record = append.into_acknowledgment().record_ids().next().unwrap();
        completed(prepare_extent_rewrite(&serving, placement, [116; 32], record).execute());
        if seam == 0 {
            completed(prepare(&serving, placement, [118; 32], &extent_payload()).execute());
            completed(prepare(&serving, placement, [119; 32], &extent_payload()).execute());
            serving.certification_publish_committed_root(); // the parent reads it from media
            std::fs::write(marker.join("reached"), b"1").unwrap();
            loop {
                std::thread::park();
            }
        }
        serving
    };
    let arrived = serving.certification_arm_retirement_kill(seam);
    std::thread::spawn(move || {
        while !arrived.load(std::sync::atomic::Ordering::Acquire) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        std::fs::write(marker.join("reached"), b"1").unwrap();
    });
    let result = serving.retire_displaced_segment();
    panic!("armed process seam returned: {result:?}");
}
