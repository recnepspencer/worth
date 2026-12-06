use std::collections::{BTreeMap, BTreeSet};

use super::*;
use worth_store_physical_format::{
    DurableExtentRecordPlacement, ExtentArenaId, ExtentArenaRange, ManifestBlockReference,
    PhysicalExtentId, PhysicalGeneration, PhysicalGenerationAuthority,
};

fn id(ordinal: u64) -> PersistedRecordIdentity {
    PersistedRecordIdentity::new([7; 16], ordinal).unwrap()
}

fn route(ordinal: u64) -> CurrentPhysicalRecordPlacement {
    let extent = PhysicalGenerationAuthority::for_canonical_physical_format()
        .record_extent_cell(PhysicalExtentId::from_raw(ordinal).unwrap())
        .with_extent_generation(PhysicalGeneration::from_raw(1).unwrap());
    CurrentPhysicalRecordPlacement::Extent(
        DurableExtentRecordPlacement::legacy_unknown(
            id(ordinal),
            extent,
            32,
            ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), (ordinal - 1) * 4096, 4096)
                .unwrap(),
        )
        .unwrap(),
    )
}

/// The commit's map borrowed as the sorted run the rewrite slices.
fn runs(
    updates: &BTreeMap<PersistedRecordIdentity, CurrentPhysicalRecordPlacement>,
) -> Vec<(&PersistedRecordIdentity, &CurrentPhysicalRecordPlacement)> {
    updates.iter().collect()
}

fn drop_runs(drops: &BTreeSet<PersistedRecordIdentity>) -> Vec<&PersistedRecordIdentity> {
    drops.iter().collect()
}

#[test]
fn leaf_removal_preserves_other_route_and_counts_one_descriptor_insert() {
    let original = vec![route(1), route(2)];
    let updates = BTreeMap::from([(id(3), route(3))]);
    let drops = BTreeSet::from([id(2)]);
    let merged = merge_leaf(&original, &runs(&updates), &drop_runs(&drops));
    assert_eq!(merged.entries, vec![route(1), route(3)]);
    assert_eq!((merged.inserted, merged.removed), (1, 1));
    assert_eq!(require_complete_drop(merged.removed, drops.len()), Ok(()));
}

#[test]
fn absent_drop_is_denied_and_complete_leaf_removal_has_empty_result() {
    let missing = BTreeSet::from([id(9)]);
    let unchanged = merge_leaf(&[route(1)], &[], &drop_runs(&missing));
    assert_eq!(unchanged.entries, vec![route(1)]);
    assert_eq!(unchanged.removed, 0);
    assert_eq!(
        require_complete_drop(unchanged.removed, missing.len()),
        Err(ManifestLookupFailure::Damaged),
    );

    let all = BTreeSet::from([id(1), id(2)]);
    let empty = merge_leaf(&[route(1), route(2)], &[], &drop_runs(&all));
    assert!(empty.entries.is_empty());
    assert_eq!(empty.removed, 2);
    assert_eq!(require_complete_drop(empty.removed, all.len()), Ok(()));
}

#[test]
fn multileaf_drop_targets_only_its_child_and_preserves_untouched_child() {
    let children = [
        ManifestBlockReference::new(1, 1, 0, 1, id(1), id(2)).unwrap(),
        ManifestBlockReference::new(1, 2, 0, 1, id(3), id(4)).unwrap(),
    ];
    let drops = BTreeSet::from([id(2)]);
    let mut discovery = super::super::super::ManifestDiscoveryCounterSnapshot::default();
    let drop_run = drop_runs(&drops);
    let assigned =
        super::super::assignment::assign_updates(&children, &[], &drop_run, &mut discovery)
            .unwrap();
    assert_eq!(assigned[0].1, drop_run.as_slice());
    assert!(assigned[1].0.is_empty() && assigned[1].1.is_empty());
    let left = merge_leaf(&[route(1), route(2)], assigned[0].0, assigned[0].1);
    assert_eq!(left.entries, vec![route(1)]);
    // rewrite_children carries an unassigned authenticated child reference
    // unchanged rather than rewriting or dropping its routes.
    assert_eq!(children[1].first(), id(3));
    assert_eq!(children[1].last(), id(4));
}

/// The map semantics the one-pass merge replaces: every update inserts or
/// replaces its record's route, then every drop removes the record's route.
fn map_merge(
    entries: &[CurrentPhysicalRecordPlacement],
    updates: &BTreeMap<PersistedRecordIdentity, CurrentPhysicalRecordPlacement>,
    drops: &BTreeSet<PersistedRecordIdentity>,
) -> (Vec<CurrentPhysicalRecordPlacement>, u64, u64) {
    let mut merged: BTreeMap<_, _> = entries
        .iter()
        .map(|entry| (entry.record(), *entry))
        .collect();
    let inserted = updates
        .iter()
        .filter(|(record, placement)| merged.insert(**record, **placement).is_none())
        .count() as u64;
    let removed = drops
        .iter()
        .filter(|record| merged.remove(record).is_some())
        .count() as u64;
    (merged.into_values().collect(), inserted, removed)
}

/// A replacement route for `ordinal`, distinct from `route(ordinal)`.
fn replacement(ordinal: u64) -> CurrentPhysicalRecordPlacement {
    let CurrentPhysicalRecordPlacement::Extent(extent) = route(ordinal + 8) else {
        unreachable!("route builds extent placements")
    };
    let moved = DurableExtentRecordPlacement::legacy_unknown(
        id(ordinal),
        extent.extent_cell(),
        32,
        extent.arena_range(),
    )
    .unwrap();
    CurrentPhysicalRecordPlacement::Extent(moved)
}

#[test]
fn one_pass_merge_equals_the_map_merge_for_every_leaf_over_five_records() {
    let members = |mask: u32| (1..=5_u64).filter(move |ordinal| mask & (1 << (ordinal - 1)) != 0);
    for leaf in 0..32 {
        let entries: Vec<_> = members(leaf).map(route).collect();
        for updated in 0..32 {
            let updates: BTreeMap<_, _> = members(updated)
                .map(|ordinal| (id(ordinal), replacement(ordinal)))
                .collect();
            for dropped in 0..32 {
                let drops: BTreeSet<_> = members(dropped).map(id).collect();
                let merged = merge_leaf(&entries, &runs(&updates), &drop_runs(&drops));
                assert_eq!(
                    (merged.entries, merged.inserted, merged.removed),
                    map_merge(&entries, &updates, &drops),
                    "leaf {leaf:05b} updates {updated:05b} drops {dropped:05b}"
                );
            }
        }
    }
}
