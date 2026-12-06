//! The sorted run, its per-child runs and the one-pass leaf merge against the
//! per-key map semantics they replace, on every small world. Mirrors
//! `specs/lean/segment_membership_runs/SegmentMembershipRuns.lean`.
use std::collections::{BTreeMap, BTreeSet};

use worth_store_physical_format::{
    PhysicalGeneration, PhysicalGenerationAuthority, PhysicalPageId, PhysicalSegmentId,
};

use super::*;

fn key(page: u64) -> SegmentPageKey {
    SegmentPageKey::new(
        PhysicalSegmentId::from_raw(1).unwrap(),
        PhysicalPageId::from_raw(page).unwrap(),
    )
}

/// The entry of `page`; `generation` tells a replacement from the original.
fn entry(page: u64, generation: u64) -> RecordSegmentPageManifestEntry {
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let segment = PhysicalSegmentId::from_raw(1).unwrap();
    let page_cell = authority
        .page_cell(segment, PhysicalPageId::from_raw(page).unwrap())
        .with_page_generation(PhysicalGeneration::from_raw(generation).unwrap());
    let segment_cell = authority
        .segment_cell(segment)
        .with_segment_generation(PhysicalGeneration::from_raw(1).unwrap());
    RecordSegmentPageManifestEntry::new(page_cell, segment_cell, 8, 0).unwrap()
}

fn child(first: u64, last: u64) -> SegmentManifestBlockReference {
    SegmentManifestBlockReference::new(1, first, 0, 0, key(first), key(last)).unwrap()
}

/// The master construction: one map, after refusing a page set and removed.
fn map_updates(
    updates: &BTreeMap<SegmentPageKey, RecordSegmentPageManifestEntry>,
    removals: &BTreeSet<SegmentPageKey>,
) -> Option<BTreeMap<SegmentPageKey, Option<RecordSegmentPageManifestEntry>>> {
    if removals.iter().any(|key| updates.contains_key(key)) {
        return None;
    }
    Some(
        updates
            .iter()
            .map(|(key, entry)| (*key, Some(*entry)))
            .chain(removals.iter().map(|key| (*key, None)))
            .collect(),
    )
}

/// The master leaf merge through a map.
fn map_merge(
    entries: &[RecordSegmentPageManifestEntry],
    updates: &[PageUpdate],
) -> Option<Vec<RecordSegmentPageManifestEntry>> {
    let mut merged = entries
        .iter()
        .map(|entry| (SegmentPageKey::from(*entry), *entry))
        .collect::<BTreeMap<_, _>>();
    for (key, update) in updates {
        match update {
            Some(entry) => {
                merged.insert(*key, *entry);
            }
            None => {
                merged.remove(key)?;
            }
        }
    }
    Some(merged.into_values().collect())
}

/// The master per-key assignment and its counted comparisons.
fn map_assign(
    children: &[SegmentManifestBlockReference],
    updates: &[PageUpdate],
) -> (Vec<Vec<PageUpdate>>, u64) {
    let mut discovery = ManifestDiscoveryCounterSnapshot::default();
    let mut assigned = vec![BTreeMap::new(); children.len()];
    for (key, entry) in updates {
        let (index, comparisons) = partition_point(children, |child| child.last() < *key);
        discovery.observe_comparisons(comparisons);
        assigned[index.min(children.len() - 1)].insert(*key, *entry);
    }
    let runs = assigned
        .into_iter()
        .map(|map| map.into_iter().collect())
        .collect();
    (runs, discovery.comparisons())
}

/// Every key in one of four states: untouched, set, removed, or both.
#[test]
fn the_sorted_run_is_the_map_construction_for_every_small_world() {
    for world in 0..4_u32.pow(6) {
        let (mut updates, mut removals) = (BTreeMap::new(), BTreeSet::new());
        for page in 1..=6_u64 {
            let state = world / 4_u32.pow(page as u32 - 1) % 4;
            if state & 1 != 0 {
                updates.insert(key(page), entry(page, 2));
            }
            if state & 2 != 0 {
                removals.insert(key(page));
            }
        }
        let expected =
            map_updates(&updates, &removals).map(|map| map.into_iter().collect::<Vec<_>>());
        assert_eq!(
            sorted_page_updates(&updates, &removals).ok(),
            expected,
            "world {world}"
        );
    }
}

/// Every leaf subset of five pages under every set/remove/untouched choice:
/// the merge equals the map merge, refusals included.
#[test]
fn the_one_pass_merge_is_the_map_merge_for_every_small_world() {
    for leaf in 0..32_u32 {
        let entries = (1..=5_u64)
            .filter(|page| leaf & (1 << (page - 1)) != 0)
            .map(|page| entry(page, 1))
            .collect::<Vec<_>>();
        for choice in 0..3_u32.pow(5) {
            let updates = (1..=5_u64)
                .filter_map(|page| match choice / 3_u32.pow(page as u32 - 1) % 3 {
                    0 => None,
                    1 => Some((key(page), Some(entry(page, 2)))),
                    _ => Some((key(page), None)),
                })
                .collect::<Vec<_>>();
            assert_eq!(
                merge_leaf(entries.clone(), &updates).ok(),
                map_merge(&entries, &updates),
                "leaf {leaf} choice {choice}"
            );
        }
    }
}

/// Three branch layouts (with gaps, a single child, keys beyond both ends)
/// under every subset of thirteen keys: the runs and their counted
/// comparisons equal the per-key map assignment.
#[test]
fn runs_equal_the_map_assignment_and_its_comparisons_for_every_small_world() {
    let layouts = [
        vec![child(2, 3), child(5, 8), child(10, 12)],
        vec![child(2, 2), child(4, 11)],
        vec![child(3, 9)],
    ];
    for children in &layouts {
        for subset in 0..(1_u32 << 13) {
            let updates = (1..=13_u64)
                .filter(|page| subset & (1 << (page - 1)) != 0)
                .map(|page| (key(page), (page % 2 == 0).then(|| entry(page, 2))))
                .collect::<Vec<_>>();
            let mut discovery = ManifestDiscoveryCounterSnapshot::default();
            let runs = assign_updates(children, &updates, &mut discovery).unwrap();
            let (expected, comparisons) = map_assign(children, &updates);
            assert_eq!(
                runs.iter().map(|run| run.to_vec()).collect::<Vec<_>>(),
                expected
            );
            assert_eq!(discovery.comparisons(), comparisons);
        }
    }
}

/// Every child's run is a slice of the commit's run, never a copy, at one
/// and ten times the keys per child.
#[test]
fn every_child_borrows_its_run_at_one_and_ten_times_the_keys() {
    for scale in [1_u64, 10] {
        let children = (0..4).map(|index| child(index * 100 + 1, index * 100 + 99));
        let children = children.collect::<Vec<_>>();
        let updates = (0..4)
            .flat_map(|index| (1..=scale).map(move |offset| index * 100 + offset))
            .map(|page| (key(page), Some(entry(page, 2))))
            .collect::<Vec<_>>();
        let runs = assign_updates(&children, &updates, &mut Default::default()).unwrap();
        let span = updates.as_ptr_range();
        for run in &runs {
            assert_eq!(run.len() as u64, scale);
            assert!(span.contains(&run.as_ptr()));
        }
    }
}

#[test]
fn a_key_moving_left_or_a_run_without_children_is_damage() {
    let children = [child(2, 3), child(5, 8)];
    let unsorted = [(key(6), None), (key(2), None)];
    assert_eq!(
        assign_updates(&children, &unsorted, &mut Default::default()),
        Err(ManifestLookupFailure::Damaged)
    );
    assert_eq!(
        assign_updates(&[], &[(key(2), None)], &mut Default::default()),
        Err(ManifestLookupFailure::Damaged)
    );
    let empty = assign_updates(&children, &[], &mut Default::default()).unwrap();
    assert!(empty.iter().all(|run| run.is_empty()) && empty.len() == 2);
}
