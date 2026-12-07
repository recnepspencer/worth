//! The canonical free-space successor lands where the publishing step lands:
//! a root left with one child is that child, and a path-copied tree off the
//! packed height for its final entry count is rebuilt packed from the
//! selected frontier, in the publishing packed writer's allocation order.
//! Recovery builds that successor as its own and adopts a dead writer's
//! candidate holding it.
use worth_store_physical_format::{
    FreeSpaceBlockReference, PhysicalFreeSpaceMembershipBlock, RecordFreeSpaceManifestEntry,
};

use super::*;
use crate::progression::planned::basis::RecoveryObservedCandidateArtifact;

const SUCCESSOR: u64 = SELECTED + 1;

#[test]
fn a_free_space_root_left_one_child_is_that_child() {
    // Leaves [1..=4] and [5]; exhausting 5 leaves the first leaf alone.
    let first = leaf(SELECTED, 1, &[1, 2, 3, 4]);
    let second = leaf(SELECTED, 2, &[5]);
    let root = branch(SELECTED, 3, vec![reference(&first), reference(&second)]);
    let kept = reference(&first);
    let selected = with_free_tree(vec![first, second, root], 4);
    selected.assert_successor(&[1, 2, 3, 4], &[], Some(kept), 4);
}

#[test]
fn shrinking_below_the_packed_height_rebuilds_one_packed_leaf() {
    // Leaves [1..=3] and [4, 5]; exhausting 1 leaves four entries, one leaf.
    let first = leaf(SELECTED, 1, &[1, 2, 3]);
    let second = leaf(SELECTED, 2, &[4, 5]);
    let root = branch(SELECTED, 3, vec![reference(&first), reference(&second)]);
    let selected = with_free_tree(vec![first, second, root], 4);
    let packed = leaf(SUCCESSOR, 4, &[2, 3, 4, 5]);
    let root = reference(&packed);
    selected.assert_successor(&[2, 3, 4, 5], &[packed], Some(root), 5);
}

#[test]
fn uneven_growth_past_the_packed_height_rebuilds_in_packed_writer_order() {
    // A height-two tree of seventeen entries: four full leaves under one
    // branch, one entry under another. Nine entries joining each full leaf
    // path-copy to height three; fifty-three entries pack at height two.
    let full = |index: u64| [10, 20, 30, 40].map(|offset| 100 * index + offset);
    let leaves: Vec<_> = (0..4)
        .map(|index| leaf(SELECTED, index + 1, &full(index)))
        .collect();
    let crowded = branch(SELECTED, 5, leaves.iter().map(reference).collect());
    let lone = leaf(SELECTED, 6, &[1000]);
    let sparse = branch(SELECTED, 7, vec![reference(&lone)]);
    let root = branch(SELECTED, 8, vec![reference(&crowded), reference(&sparse)]);
    let mut source = leaves;
    source.extend([crowded, lone, sparse, root]);
    let selected = with_free_tree(source, 9);

    let mut owners: Vec<u64> = (0..4)
        .flat_map(|index| (100 * index + 1..=100 * index + 9).chain(full(index)))
        .collect();
    owners.push(1000);
    assert_eq!(owners.len(), 53);
    let chunk = |index: usize| &owners[index * 4..(index * 4 + 4).min(53)];
    // The packed writer's order: a branch as soon as its level fills, then
    // the partial tail branched lowest level first.
    let mut expected = Vec::new();
    let mut level_one = Vec::new();
    for group in 0..3 {
        let children = (0..4)
            .map(|index| {
                place(&mut expected, |at| {
                    leaf(SUCCESSOR, at, chunk(group * 4 + index))
                })
            })
            .collect();
        level_one.push(place(&mut expected, |at| branch(SUCCESSOR, at, children)));
    }
    let tail = vec![
        place(&mut expected, |at| leaf(SUCCESSOR, at, chunk(12))),
        place(&mut expected, |at| leaf(SUCCESSOR, at, chunk(13))),
    ];
    level_one.push(place(&mut expected, |at| branch(SUCCESSOR, at, tail)));
    let root = place(&mut expected, |at| branch(SUCCESSOR, at, level_one));
    assert_eq!((root.level(), root.block()), (2, 27));
    selected.assert_successor(&owners, &expected, Some(root), 28);
}

impl Selected {
    /// Asserts that recovery's own successor for final free entries `owners`
    /// writes exactly the free blocks `expected` and a header at `root` with
    /// frontier `next_block`, and that a candidate holding them is adopted.
    fn assert_successor(
        &self,
        owners: &[u64],
        expected: &[PhysicalFreeSpaceMembershipBlock],
        root: Option<FreeSpaceBlockReference>,
        next_block: u64,
    ) {
        let final_inventory = inventory::FinalInventory {
            placements: vec![route(1, 0), route(2, 4096)],
            segments: vec![page(6)],
            free: owners.iter().copied().map(entry).collect(),
            next_segment: 1,
            next_page: 1,
            next_extent: 4,
            next_arena: 2,
            capacity: CAPACITY,
            last_inline_record: None,
            last_inline_segment: None,
        };
        let header = DurableFreeSpaceManifestHeader::new(
            SUCCESSOR,
            TREE,
            CAPACITY,
            16,
            owners.len() as u64,
            1,
            1,
            4,
            2,
            8192,
            4096,
            next_block,
            root,
        )
        .unwrap();
        let mut allowance = PlanningResidentAllowance::new(0, 1 << 24).unwrap();
        let (_, build) = build_new(
            &self.base,
            &self.source,
            &final_inventory,
            format(),
            false,
            &mut allowance,
        )
        .expect("recovery builds the canonical free-space successor");
        let mut emitted: Vec<_> = build
            .artifacts
            .iter()
            .map(|item| (item.artifact, item.bytes.to_vec()))
            .collect();
        drop(build);
        emitted.sort();
        let free_blocks: Vec<_> = emitted
            .iter()
            .filter(|(artifact, _)| {
                matches!(
                    artifact,
                    RecordArtifactFile::FreeSpaceMembershipBlock { .. }
                )
            })
            .cloned()
            .collect();
        let mut wanted: Vec<_> = expected.iter().map(artifact).collect();
        wanted.sort();
        assert_eq!(free_blocks, wanted, "exactly the publishing step's blocks");
        let manifest = RecordArtifactFile::FreeSpaceManifest {
            generation: SUCCESSOR,
        };
        let written = emitted.iter().find(|(artifact, _)| *artifact == manifest);
        assert_eq!(written, Some(&(manifest, header.encode(format()))));

        let observed: Vec<_> = emitted
            .into_iter()
            .map(|(artifact, bytes)| RecoveryObservedCandidateArtifact {
                artifact,
                bytes: bytes.into_boxed_slice(),
            })
            .collect();
        let mut allowance = PlanningResidentAllowance::new(0, 1 << 24).unwrap();
        let matcher = CanonicalCandidate::observed(format(), SUCCESSOR, &observed).unwrap();
        let (_, matcher) = canonical_successor::derive(
            &self.base,
            &self.source,
            &final_inventory,
            matcher,
            false,
            &mut allowance,
        )
        .expect("a candidate holding the canonical free-space successor matches");
        matcher
            .finish_match()
            .expect("every observed artifact is canonical");
    }
}

/// The fixture with a selected free-space tree of `blocks`, the last its root.
fn with_free_tree(blocks: Vec<PhysicalFreeSpaceMembershipBlock>, next_block: u64) -> Selected {
    let mut selected = Selected::new();
    let root = blocks.last().map(reference);
    let entries: Vec<_> = blocks
        .iter()
        .filter_map(PhysicalFreeSpaceMembershipBlock::entries)
        .flatten()
        .copied()
        .collect();
    selected.source.free_space = DurableFreeSpaceManifestHeader::new(
        SELECTED,
        TREE,
        CAPACITY,
        16,
        entries.len() as u64,
        1,
        1,
        3,
        2,
        8192,
        4096,
        next_block,
        root,
    )
    .unwrap();
    selected.source.free_entries = entries.into_boxed_slice();
    selected.source.free_topology = blocks
        .into_iter()
        .map(|block| ((block.generation(), block.block()), block))
        .collect();
    selected
}

fn entry(owner: u64) -> RecordFreeSpaceManifestEntry {
    RecordFreeSpaceManifestEntry::inline_frontier(owner, 1, 1, 1).unwrap()
}

fn leaf(generation: u64, block: u64, owners: &[u64]) -> PhysicalFreeSpaceMembershipBlock {
    let entries = owners.iter().copied().map(entry).collect();
    PhysicalFreeSpaceMembershipBlock::leaf(TREE, generation, block, entries, CAPACITY).unwrap()
}

fn branch(
    generation: u64,
    block: u64,
    children: Vec<FreeSpaceBlockReference>,
) -> PhysicalFreeSpaceMembershipBlock {
    let level = children[0].level() + 1;
    PhysicalFreeSpaceMembershipBlock::branch(TREE, generation, block, level, children, CAPACITY)
        .unwrap()
}

/// Writes the next successor block from the selected frontier, block 9.
fn place(
    written: &mut Vec<PhysicalFreeSpaceMembershipBlock>,
    make: impl FnOnce(u64) -> PhysicalFreeSpaceMembershipBlock,
) -> FreeSpaceBlockReference {
    let block = make(9 + written.len() as u64);
    let placed = reference(&block);
    written.push(block);
    placed
}

fn reference(block: &PhysicalFreeSpaceMembershipBlock) -> FreeSpaceBlockReference {
    block.reference(
        durable_frame_seal(&block.encode(format())).expect("an encoded block is a sealed frame"),
    )
}

fn artifact(block: &PhysicalFreeSpaceMembershipBlock) -> (RecordArtifactFile, Vec<u8>) {
    (
        RecordArtifactFile::FreeSpaceMembershipBlock {
            generation: block.generation(),
            block: block.block(),
        },
        block.encode(format()),
    )
}
