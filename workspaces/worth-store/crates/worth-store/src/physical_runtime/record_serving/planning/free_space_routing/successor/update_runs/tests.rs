//! The free-space run, its per-child runs and the one-pass leaf merge against
//! the per-key map semantics they replace, on every small world. Mirrors
//! `specs/lean/free_space_update_runs/FreeSpaceUpdateRuns.lean`.
use std::collections::BTreeMap;

use super::*;

fn key(segment: u64) -> FreeSpaceKey {
    FreeSpaceKey::inline(segment).unwrap()
}

/// The frontier entry of `segment`; `generation` tells a replacement from
/// the original.
fn entry(segment: u64, generation: u64) -> RecordFreeSpaceManifestEntry {
    RecordFreeSpaceManifestEntry::inline_frontier(segment, 2, 3, generation).unwrap()
}

fn child(first: u64, last: u64) -> FreeSpaceBlockReference {
    FreeSpaceBlockReference::new(1, first, 0, 0, key(first), key(last)).unwrap()
}

/// The master leaf merge: collect the leaf into a map, apply each update,
/// count insertions and removals, collect it back.
fn map_merge(
    entries: &[RecordFreeSpaceManifestEntry],
    updates: &BTreeMap<FreeSpaceKey, FreeSpaceUpdate>,
) -> (Vec<RecordFreeSpaceManifestEntry>, u64, u64) {
    let mut merged = entries
        .iter()
        .map(|entry| (FreeSpaceKey::from(*entry), *entry))
        .collect::<BTreeMap<_, _>>();
    let (mut inserted, mut removed) = (0, 0);
    for (key, update) in updates {
        match update {
            FreeSpaceUpdate::Available(entry) => {
                inserted += u64::from(merged.insert(*key, *entry).is_none());
            }
            FreeSpaceUpdate::Exhausted => removed += u64::from(merged.remove(key).is_some()),
        }
    }
    (merged.into_values().collect(), inserted, removed)
}

/// The master per-key assignment into a map per child, with its counted
/// comparisons.
fn map_assign(
    children: &[FreeSpaceBlockReference],
    updates: &BTreeMap<FreeSpaceKey, FreeSpaceUpdate>,
) -> (Vec<Vec<KeyedUpdate>>, u64) {
    let mut discovery = ManifestDiscoveryCounterSnapshot::default();
    let mut assigned = vec![BTreeMap::new(); children.len()];
    for (key, update) in updates {
        let (index, comparisons) = partition_point(children, |child| child.last() < *key);
        discovery.observe_comparisons(comparisons);
        assigned[index.min(children.len() - 1)].insert(*key, *update);
    }
    let runs = assigned
        .into_iter()
        .map(|map| map.into_iter().collect())
        .collect();
    (runs, discovery.comparisons())
}

fn keyed(update: &KeyedUpdate) -> (FreeSpaceKey, Option<RecordFreeSpaceManifestEntry>) {
    match update.1 {
        FreeSpaceUpdate::Available(entry) => (update.0, Some(entry)),
        FreeSpaceUpdate::Exhausted => (update.0, None),
    }
}

/// Every leaf subset of five segments under every available, exhausted or
/// untouched choice: the merge and its counts equal the map merge, including
/// an exhausted key the leaf does not hold (no removal, no refusal).
#[test]
fn the_one_pass_merge_is_the_map_merge_for_every_small_world() {
    for leaf in 0..32_u32 {
        let entries = (1..=5_u64)
            .filter(|segment| leaf & (1 << (segment - 1)) != 0)
            .map(|segment| entry(segment, 1))
            .collect::<Vec<_>>();
        for choice in 0..3_u32.pow(5) {
            let updates = (1..=5_u64)
                .filter_map(|segment| match choice / 3_u32.pow(segment as u32 - 1) % 3 {
                    0 => None,
                    1 => Some((key(segment), FreeSpaceUpdate::Available(entry(segment, 2)))),
                    _ => Some((key(segment), FreeSpaceUpdate::Exhausted)),
                })
                .collect::<BTreeMap<_, _>>();
            let merged = merge_leaf(entries.clone(), &sorted_updates(&updates));
            assert_eq!(
                (merged.entries, merged.inserted, merged.removed),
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
                .filter(|segment| subset & (1 << (segment - 1)) != 0)
                .map(|segment| {
                    let update = if segment % 2 == 0 {
                        FreeSpaceUpdate::Available(entry(segment, 2))
                    } else {
                        FreeSpaceUpdate::Exhausted
                    };
                    (key(segment), update)
                })
                .collect::<BTreeMap<_, _>>();
            let run = sorted_updates(&updates);
            let mut discovery = ManifestDiscoveryCounterSnapshot::default();
            let runs = assign_updates(children, &run, &mut discovery).unwrap();
            let (expected, comparisons) = map_assign(children, &updates);
            assert_eq!(
                runs.iter()
                    .map(|run| run.iter().map(keyed).collect::<Vec<_>>())
                    .collect::<Vec<_>>(),
                expected
                    .iter()
                    .map(|run| run.iter().map(keyed).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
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
        let children = (0..4)
            .map(|index| child(index * 100 + 1, index * 100 + 99))
            .collect::<Vec<_>>();
        let updates = (0..4)
            .flat_map(|index| (1..=scale).map(move |offset| index * 100 + offset))
            .map(|segment| (key(segment), FreeSpaceUpdate::Exhausted))
            .collect::<BTreeMap<_, _>>();
        let run = sorted_updates(&updates);
        let runs = assign_updates(&children, &run, &mut Default::default()).unwrap();
        let span = run.as_ptr_range();
        for child_run in &runs {
            assert_eq!(child_run.len() as u64, scale);
            assert!(span.contains(&child_run.as_ptr()));
        }
    }
}

#[test]
fn a_key_moving_left_or_a_run_without_children_is_damage() {
    let children = [child(2, 3), child(5, 8)];
    let unsorted = [
        (key(6), FreeSpaceUpdate::Exhausted),
        (key(2), FreeSpaceUpdate::Exhausted),
    ];
    assert_eq!(
        assign_updates(&children, &unsorted, &mut Default::default()).err(),
        Some(ManifestLookupFailure::Damaged)
    );
    assert_eq!(
        assign_updates(
            &[],
            &[(key(2), FreeSpaceUpdate::Exhausted)],
            &mut Default::default()
        )
        .err(),
        Some(ManifestLookupFailure::Damaged)
    );
    let empty = assign_updates(&children, &[], &mut Default::default()).unwrap();
    assert!(empty.iter().all(|run| run.is_empty()) && empty.len() == 2);
}
