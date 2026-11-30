use super::*;
use std::collections::BTreeMap;
use worth_store_physical_format::{
    DurableExtentRecordPlacement, DurableFreeSpaceManifestHeader, ExtentArenaId, ExtentArenaRange,
    FreeSpaceBlockReference, PersistedInlineSegmentAllocation, PersistedRecordIdentity,
    PhysicalExtentId, PhysicalGeneration, PhysicalGenerationAuthority, PhysicalPageId,
    PhysicalSegmentId,
};

fn allowance() -> PlanningResidentAllowance {
    PlanningResidentAllowance::new(0, 1 << 20).unwrap()
}

fn source(
    entries: Vec<RecordFreeSpaceManifestEntry>,
    next_arena: u64,
) -> RecoverySelectedSourceInventory {
    let root = entries.first().zip(entries.last()).map(|(first, last)| {
        FreeSpaceBlockReference::new(
            1,
            1,
            0,
            1,
            FreeSpaceKey::from(*first),
            FreeSpaceKey::from(*last),
        )
        .unwrap()
    });
    let free_space = DurableFreeSpaceManifestHeader::new(
        1,
        7,
        4,
        4,
        entries.len() as u64,
        1,
        1,
        1,
        next_arena,
        32768,
        4096,
        if root.is_some() { 2 } else { 1 },
        root,
    )
    .unwrap();
    RecoverySelectedSourceInventory {
        free_space,
        segment_pages: BTreeMap::new(),
        segment_topology: BTreeMap::new(),
        free_entries: entries.into_boxed_slice(),
        free_topology: BTreeMap::new(),
        source_artifacts: Box::new([]),
    }
}

fn segment_entry(block: u64) -> RecordSegmentPageManifestEntry {
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let segment = PhysicalSegmentId::from_raw(1).unwrap();
    let generation = PhysicalGeneration::from_raw(1).unwrap();
    RecordSegmentPageManifestEntry::new(
        authority
            .page_cell(segment, PhysicalPageId::from_raw(1).unwrap())
            .with_page_generation(generation),
        authority
            .segment_cell(segment)
            .with_segment_generation(generation),
        u32::try_from(block).unwrap(),
        0,
    )
    .unwrap()
}

#[test]
fn repeated_segment_update_keeps_last_ordinal_and_exhausted_inline_is_removed() {
    let inline = RecordFreeSpaceManifestEntry::inline_frontier(1, 1, 4, 1).unwrap();
    let source = source(vec![inline], 1);
    let updates = [
        RecoverySegmentRoutingAction {
            ordinal: 1,
            key: (
                segment_entry(2).page_cell().segment_id().get(),
                segment_entry(2).page().get(),
            ),
            update: Some(segment_entry(2)),
        },
        RecoverySegmentRoutingAction {
            ordinal: 2,
            key: (
                segment_entry(3).page_cell().segment_id().get(),
                segment_entry(3).page().get(),
            ),
            update: Some(segment_entry(3)),
        },
    ];
    let segments = fold_segments(&source, &updates, &mut allowance()).unwrap();
    assert_eq!(segments, vec![segment_entry(3)]);

    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let segment = authority
        .segment_cell(PhysicalSegmentId::from_raw(1).unwrap())
        .with_segment_generation(PhysicalGeneration::from_raw(2).unwrap());
    let exhausted = PersistedInlineSegmentAllocation::new(segment, 4, 4).unwrap();
    let state =
        PersistedPhysicalRecoveryRootState::new(1, 1, 4, vec![exhausted], None, None).unwrap();
    assert!(fold_free(&source, &[state], &mut allowance())
        .unwrap()
        .is_empty());
}

#[test]
fn segment_removal_drops_a_held_page_and_refuses_an_absent_one() {
    let source = source(Vec::new(), 1);
    let key = (1, 1);
    let actions = [
        RecoverySegmentRoutingAction {
            ordinal: 1,
            key,
            update: Some(segment_entry(2)),
        },
        RecoverySegmentRoutingAction {
            ordinal: 2,
            key,
            update: None,
        },
    ];
    assert!(fold_segments(&source, &actions, &mut allowance())
        .unwrap()
        .is_empty());
    let absent = [RecoverySegmentRoutingAction {
        ordinal: 1,
        key,
        update: None,
    }];
    assert!(fold_segments(&source, &absent, &mut allowance()).is_err());
}

#[test]
fn removing_a_held_page_twice_refuses() {
    let source = source(Vec::new(), 1);
    let key = (1, 1);
    let action = |ordinal, update| RecoverySegmentRoutingAction {
        ordinal,
        key,
        update,
    };
    let twice = [
        action(1, Some(segment_entry(2))),
        action(2, None),
        action(3, None),
    ];
    assert!(fold_segments(&source, &twice, &mut allowance()).is_err());
    // A page removed and then set again is held once more.
    let readded = [
        action(1, Some(segment_entry(2))),
        action(2, None),
        action(3, Some(segment_entry(3))),
    ];
    assert_eq!(
        fold_segments(&source, &readded, &mut allowance()).unwrap(),
        vec![segment_entry(3)]
    );
}

#[test]
fn a_candidate_tail_no_route_reaches_leaves_no_tail() {
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let segment = authority
        .segment_cell(PhysicalSegmentId::from_raw(1).unwrap())
        .with_segment_generation(PhysicalGeneration::from_raw(1).unwrap());
    let routed = projected(1, 0).placement();
    let selected_tail = (Some(routed.record()), Some(segment));
    assert_eq!(
        final_inline_tail(&[], selected_tail, &[routed]),
        selected_tail
    );
    // The replayed member released the selected tail and placed nothing inline.
    assert_eq!(final_inline_tail(&[], selected_tail, &[]), (None, None));
    let released = PersistedRecordIdentity::new([9; 16], 7).unwrap();
    let state = PersistedPhysicalRecoveryRootState::new(
        1,
        1,
        4,
        vec![],
        Some(released),
        Some(segment),
    )
    .unwrap();
    assert_eq!(
        final_inline_tail(&[state], selected_tail, &[routed]),
        (None, None)
    );
}

fn arena_entry(offset: u64, length: u64, generation: u64) -> RecordFreeSpaceManifestEntry {
    RecordFreeSpaceManifestEntry::arena_range(
        ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), offset, length).unwrap(),
        generation,
    )
    .unwrap()
}

fn projected(ordinal: u64, offset: u64) -> RecoveryBaseImageAction {
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let extent = authority
        .record_extent_cell(PhysicalExtentId::from_raw(ordinal).unwrap())
        .with_extent_generation(PhysicalGeneration::from_raw(1).unwrap());
    let record = PersistedRecordIdentity::new([9; 16], ordinal).unwrap();
    let range = ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), offset, 4096).unwrap();
    let placement = CurrentPhysicalRecordPlacement::Extent(
        DurableExtentRecordPlacement::legacy_unknown(record, extent, 23, range).unwrap(),
    );
    RecoveryBaseImageAction::ProjectRecoveryPlacement { ordinal, placement }
}

#[test]
fn two_ranges_split_one_arena_without_changing_untouched_generation() {
    let old = vec![arena_entry(0, 16384, 1), arena_entry(20480, 4096, 1)];
    let source = source(old.clone(), 2);
    let actions = [projected(1, 4096), projected(2, 12288)];
    let (result, next_arena) =
        arenas::subtract(&source, &actions, 2, 8, old, &mut allowance()).unwrap();
    assert_eq!(next_arena, 2);
    assert_eq!(
        result,
        vec![
            arena_entry(0, 4096, 2),
            arena_entry(8192, 4096, 2),
            arena_entry(20480, 4096, 1),
        ]
    );
}
