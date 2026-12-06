//! Contiguous update runs assign every record to exactly the child the
//! per-record map assignment chose, with the same counted comparisons, and
//! hand each child a slice of the commit's run instead of a copy.
use std::collections::{BTreeMap, BTreeSet};

use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurableExtentRecordPlacement, ExtentArenaId, ExtentArenaRange,
    ManifestBlockReference, PersistedRecordIdentity, PhysicalExtentId, PhysicalGeneration,
    PhysicalGenerationAuthority,
};

use super::super::super::{ManifestDiscoveryCounterSnapshot, ManifestLookupFailure};
use super::{assign_updates, run_lengths};

type Assigned = Vec<(
    BTreeMap<PersistedRecordIdentity, CurrentPhysicalRecordPlacement>,
    BTreeSet<PersistedRecordIdentity>,
)>;

fn id(ordinal: u64) -> PersistedRecordIdentity {
    PersistedRecordIdentity::new([7; 16], ordinal).unwrap()
}

fn route(ordinal: u64) -> CurrentPhysicalRecordPlacement {
    let extent = PhysicalGenerationAuthority::for_canonical_physical_format()
        .record_extent_cell(PhysicalExtentId::from_raw(ordinal).unwrap())
        .with_extent_generation(PhysicalGeneration::from_raw(1).unwrap());
    let range =
        ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), ordinal * 4096, 4096).unwrap();
    CurrentPhysicalRecordPlacement::Extent(
        DurableExtentRecordPlacement::legacy_unknown(id(ordinal), extent, 32, range).unwrap(),
    )
}

fn child(block: u64, first: u64, last: u64) -> ManifestBlockReference {
    ManifestBlockReference::new(1, block, 0, 1, id(first), id(last)).unwrap()
}

/// The per-record map assignment the runs replace, comparisons included.
fn map_assignment(
    children: &[ManifestBlockReference],
    updates: &BTreeMap<PersistedRecordIdentity, CurrentPhysicalRecordPlacement>,
    drops: &BTreeSet<PersistedRecordIdentity>,
    discovery: &mut ManifestDiscoveryCounterSnapshot,
) -> Assigned {
    let mut assigned = vec![(BTreeMap::new(), BTreeSet::new()); children.len()];
    let mut place = |record: PersistedRecordIdentity| {
        let (index, comparisons) =
            super::super::super::super::counted_search::partition_point(children, |child| {
                child.last() < record
            });
        discovery.observe_comparisons(comparisons);
        index.min(children.len() - 1)
    };
    for (record, placement) in updates {
        let index = place(*record);
        assigned[index].0.insert(*record, *placement);
    }
    for record in drops {
        let index = place(*record);
        assigned[index].1.insert(*record);
    }
    assigned
}

fn owned(runs: &[(&super::UpdateRun<'_>, &super::DropRun<'_>)]) -> Assigned {
    runs.iter()
        .map(|(updates, drops)| {
            (
                updates
                    .iter()
                    .map(|(record, route)| (**record, **route))
                    .collect(),
                drops.iter().map(|record| **record).collect(),
            )
        })
        .collect()
}

#[test]
fn runs_equal_the_map_assignment_and_its_comparisons_for_every_small_world() {
    // Children with gaps between their key ranges, so records also fall
    // before, between and after them.
    let layouts = [
        vec![child(1, 2, 3)],
        vec![child(1, 2, 3), child(2, 5, 6)],
        vec![child(1, 1, 2), child(2, 4, 4), child(3, 6, 7)],
    ];
    let members = |mask: u32| (1..=8_u64).filter(move |ordinal| mask & (1 << (ordinal - 1)) != 0);
    for children in &layouts {
        for updated in 0..256 {
            let updates: BTreeMap<_, _> = members(updated).map(|o| (id(o), route(o))).collect();
            let update_run = updates.iter().collect::<Vec<_>>();
            for dropped in (0..256).step_by(7) {
                let drops: BTreeSet<_> = members(dropped).map(id).collect();
                let drop_run = drops.iter().collect::<Vec<_>>();
                let mut expected_discovery = ManifestDiscoveryCounterSnapshot::default();
                let expected = map_assignment(children, &updates, &drops, &mut expected_discovery);
                let mut discovery = ManifestDiscoveryCounterSnapshot::default();
                let runs =
                    assign_updates(children, &update_run, &drop_run, &mut discovery).unwrap();
                assert_eq!(
                    owned(&runs),
                    expected,
                    "updates {updated:08b} drops {dropped:08b}"
                );
                assert_eq!(discovery, expected_discovery);
            }
        }
    }
}

#[test]
fn every_child_borrows_its_run_from_the_commit_at_one_and_ten_times_the_records() {
    for scale in [1_u64, 10] {
        let children = (0..4)
            .map(|index| child(index + 1, index * 100 + 1, index * 100 + 100))
            .collect::<Vec<_>>();
        let updates: BTreeMap<_, _> = (1..=40 * scale)
            .map(|step| step * 10 / scale)
            .map(|o| (id(o), route(o)))
            .collect();
        let update_run = updates.iter().collect::<Vec<_>>();
        let runs = assign_updates(
            &children,
            &update_run,
            &[],
            &mut ManifestDiscoveryCounterSnapshot::default(),
        )
        .unwrap();
        // The runs tile the commit's run in order: nothing is copied.
        let mut next = update_run.as_ptr();
        for (child_updates, _) in &runs {
            assert_eq!(child_updates.as_ptr(), next);
            next = next.wrapping_add(child_updates.len());
        }
        assert_eq!(
            runs.iter().map(|(run, _)| run.len()).sum::<usize>(),
            update_run.len()
        );
        assert!(runs.iter().all(|(run, _)| run.len() as u64 == 10 * scale));
    }
}

#[test]
fn a_child_index_moving_left_is_damage_not_a_misassignment() {
    // Strictly ordered children never move a later record left; a sequence
    // that does is refused rather than split into wrong runs.
    assert_eq!(run_lengths(3, [0, 2, 2].into_iter()), Ok(vec![1, 0, 2]));
    assert_eq!(
        run_lengths(3, [0, 2, 1].into_iter()),
        Err(ManifestLookupFailure::Damaged)
    );
}
