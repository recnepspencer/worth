use crate::store_durability_fixtures::durability_admission::managed_mutation::extent_record_rewrite::arena_inspection::recover_dry_run;
use crate::store_durability_fixtures::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::arena_retirement_crash::copied_record;
use worth_store_physical_format::{CurrentPhysicalRecordPlacement, DurableRootSelector};
use worth_store_testkit_store::physical_record_journeys::manifest_fixture::{current_extent_route, read_retained_topology};

use {worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::inspect_wal_inventory, worth_store_testkit_store::durability_admission::independent_wal_oracle::copy_intent::produced_copy_intents, worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::produced_retirement_payloads};
use {worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::extent_frame_fixture::arena_file, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::completed, worth_store_testkit_store::physical_record_journeys::configuration, worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::prepare};

#[test]
fn deleted_arena_with_pruned_wal_is_not_claimed_from_unaddressed_root() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("store");
    crate::store_durability_fixtures::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::arena_retirement_crash::kill_at_seam_with_policy(directory.path(), 2, true);
    let initial_wal = inspect_wal_inventory(&root).unwrap();
    let original_segments = initial_wal.segments().to_vec();
    let copied = copied_record(&root);
    let destination = current_extent_route(&root, copied);
    assert_eq!(
        produced_retirement_payloads(&root)
            .iter()
            .filter(|record| record.kind == worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::IndependentRetiredKind::Arena
                && record.action == worth_store_testkit_store::physical_record_journeys::durability_admission::independent_wal_oracle::retirement_redo::IndependentRetirementAction::Intent)
            .count(),
        1,
        "the killed deletion originally retained one arena retirement intent"
    );
    let deleted = arena_file(&root, 1);
    assert!(
        !deleted.exists(),
        "the child was killed after real arena deletion"
    );
    let serving = crate::store_durability_fixtures::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::arena_retirement::reopen_with_small_copy_wal(&root);
    serving.retire_displaced_segment().unwrap();
    let (format, _, _) = configuration();
    let placement = worth_store::physical_runtime::PhysicalRecordPlacementPolicy::builder()
        .arena_capacity(
            worth_store::physical_runtime::ExtentArenaCapacity::bytes(64 << 20).unwrap(),
        )
        .arena_evacuation(
            worth_store::physical_runtime::ArenaEvacuationThreshold::percent(99).unwrap(),
        )
        .admit(format)
        .unwrap();
    let rotating_payload = vec![73; 40_000];
    for ordinal in 3..=32 {
        completed(prepare(&serving, placement, [100 + ordinal; 32], &rotating_payload).execute());
        crate::store_durability_fixtures::physical_record_journeys::durability_admission::managed_mutation::extent_record_rewrite::evacuation::copy_checkpoint(&serving, ordinal);
        if produced_copy_intents(&root).is_empty() && produced_retirement_payloads(&root).is_empty()
        {
            break;
        }
    }
    serving.close();
    assert!(!deleted.exists());
    assert!(
        produced_copy_intents(&root).is_empty() && produced_retirement_payloads(&root).is_empty(),
        "the historical classification must not borrow reclaimed WAL provenance"
    );
    let remaining_wal = inspect_wal_inventory(&root).unwrap();
    assert!(
        original_segments
            .iter()
            .any(|segment| !remaining_wal.segments().contains(segment)),
        "a real checkpoint must reclaim at least one original WAL segment"
    );
    let selected = std::fs::read(root.join("families/records/root-current.selector")).unwrap();
    let previous = std::fs::read(root.join("families/records/root-previous.selector")).unwrap();
    let selected = DurableRootSelector::decode(&selected)
        .unwrap()
        .root_generation();
    let previous = DurableRootSelector::decode(&previous)
        .unwrap()
        .root_generation();
    assert!(previous > 3 && selected > previous);
    assert!(
        root.join("families/records/roots/root-0000000000000003.manifest")
            .exists(),
        "the obsolete manifest still exists beyond both retained selectors"
    );
    let data = recover_dry_run(&root);
    assert_eq!(data["root_generation"], selected);
    assert_eq!(data["previous_root_generation"], previous);
    assert_eq!(current_extent_route(&root, copied), destination);

    let retained = read_retained_topology(&root, format.declaration(), previous).unwrap();
    assert!(
        retained.placements().iter().any(|placement| {
            matches!(placement, CurrentPhysicalRecordPlacement::Extent(extent)
            if extent.record() == copied
                && extent.arena_range().arena().get() == destination.arena
                && extent.arena_range().offset() == destination.offset
                && extent.arena_range().length() == destination.length)
        }),
        "the retained predecessor still routes the copied record to the surviving arena"
    );
}
