use std::collections::BTreeMap;

use worth_store_physical_format::{
    DurableExtentRecordPlacement, ExtentArenaId, ExtentArenaRange, PhysicalExtentId,
    PhysicalGeneration, PhysicalGenerationAuthority,
};

use super::*;

const TREE: u64 = 3;
const CAPACITY: u16 = 8;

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

/// A routing tree of decoded blocks by block number, counting every load.
struct Tree {
    blocks: BTreeMap<u64, PhysicalRootRoutingBlock>,
    root: ManifestBlockReference,
    failing: Option<u64>,
    loads: usize,
}

impl Tree {
    /// One root branch over leaves of `ordinals`; the root reference spans
    /// `root_range`, which a well-formed tree takes from its children.
    fn new(leaves: &[&[u64]], root_range: Option<(u64, u64)>) -> Self {
        let mut blocks = BTreeMap::new();
        let mut children = Vec::new();
        for (index, ordinals) in leaves.iter().enumerate() {
            let block = index as u64 + 2;
            let entries = ordinals.iter().copied().map(route).collect();
            let leaf = PhysicalRootRoutingBlock::leaf(TREE, 1, block, entries, CAPACITY).unwrap();
            let (first, last) = (ordinals[0], ordinals[ordinals.len() - 1]);
            children
                .push(ManifestBlockReference::new(1, block, 0, 0, id(first), id(last)).unwrap());
            blocks.insert(block, leaf);
        }
        let (first, last) = root_range.unwrap_or((
            children[0].first().ordinal(),
            children[children.len() - 1].last().ordinal(),
        ));
        let branch = PhysicalRootRoutingBlock::branch(TREE, 1, 1, 1, children, CAPACITY).unwrap();
        blocks.insert(1, branch);
        let root = ManifestBlockReference::new(1, 1, 1, 0, id(first), id(last)).unwrap();
        Self {
            blocks,
            root,
            failing: None,
            loads: 0,
        }
    }

    fn load(&mut self, reference: ManifestBlockReference) -> Result<PhysicalRootRoutingBlock, u64> {
        self.loads += 1;
        if self.failing == Some(reference.block()) {
            return Err(reference.block());
        }
        Ok(self.blocks[&reference.block()].clone())
    }

    fn fresh(&mut self, ordinal: u64) -> Result<Option<CurrentPhysicalRecordPlacement>, u64> {
        let root = Some(self.root);
        let mut blocks = Fresh {
            tree: self,
            current: None,
        };
        locate_through(&mut blocks, root, id(ordinal), &mut Default::default())
    }

    fn through(
        &mut self,
        path: &mut RoutePath,
        ordinal: u64,
    ) -> Result<Option<CurrentPhysicalRecordPlacement>, u64> {
        let root = Some(self.root);
        let mut blocks = Kept { tree: self, path };
        locate_through(&mut blocks, root, id(ordinal), &mut Default::default())
    }
}

/// Every level loaded, as `ManifestReader::locate` reads.
struct Fresh<'tree> {
    tree: &'tree mut Tree,
    current: Option<PhysicalRootRoutingBlock>,
}

impl RouteBlocks for Fresh<'_> {
    type Failure = u64;

    fn block(
        &mut self,
        _depth: usize,
        reference: ManifestBlockReference,
        _counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<&PhysicalRootRoutingBlock, u64> {
        let block = self.tree.load(reference)?;
        Ok(self.current.insert(block))
    }
}

/// Levels read through a kept route path, as `SelectedInlineRoutes` reads.
struct Kept<'tree, 'path> {
    tree: &'tree mut Tree,
    path: &'path mut RoutePath,
}

impl RouteBlocks for Kept<'_, '_> {
    type Failure = u64;

    fn block(
        &mut self,
        depth: usize,
        reference: ManifestBlockReference,
        _counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<&PhysicalRootRoutingBlock, u64> {
        let tree = &mut *self.tree;
        self.path.block(depth, reference, || tree.load(reference))
    }
}

/// Every order of every probe (present, absent, between and beyond leaves)
/// answers through a kept path exactly as a fresh descent does.
fn assert_path_matches_fresh(tree: &mut Tree, probes: &[u64]) {
    let orders = [
        probes.to_vec(),
        probes.iter().rev().copied().collect(),
        probes
            .iter()
            .step_by(2)
            .chain(probes.iter().skip(1).step_by(2))
            .copied()
            .collect(),
    ];
    for order in orders {
        let mut path = RoutePath::default();
        for &ordinal in &order {
            assert_eq!(
                tree.through(&mut path, ordinal),
                tree.fresh(ordinal),
                "record {ordinal}"
            );
        }
    }
}

#[test]
fn a_kept_path_answers_every_record_exactly_as_a_fresh_descent() {
    let mut tree = Tree::new(&[&[2, 3, 5], &[7, 8, 9], &[11, 13]], None);
    assert_path_matches_fresh(&mut tree, &(1..=15).collect::<Vec<_>>());
    assert_eq!(tree.fresh(8), Ok(Some(route(8))));
    assert_eq!(tree.fresh(6), Ok(None));
}

/// Replayed by `vector_wide_leaf_routes_only_what_the_descent_reaches` in
/// `specs/lean/route_path_descent/RoutePathDescent.lean`.
#[test]
fn a_leaf_wider_than_its_root_reference_routes_only_what_the_descent_reaches() {
    // Admission checks sibling order, not that a child's range nests in its
    // parent's. A cursor that answered from the cached leaf whenever the leaf
    // range holds the record would route 8 and 9 here; the descent does not.
    let mut tree = Tree::new(&[&[2, 3], &[6, 8, 9]], Some((2, 7)));
    let mut path = RoutePath::default();
    assert_eq!(tree.through(&mut path, 6), Ok(Some(route(6))));
    assert_eq!(tree.through(&mut path, 8), Ok(None));
    assert_eq!(tree.fresh(8), Ok(None));
    assert_path_matches_fresh(&mut tree, &(1..=10).collect::<Vec<_>>());
}

/// Replayed by `vector_shared_leaf_loads_root_and_leaf_once` in
/// `specs/lean/route_path_descent/RoutePathDescent.lean`.
#[test]
fn records_under_one_leaf_load_each_block_of_their_path_once() {
    let mut tree = Tree::new(&[&[1, 2, 3, 4, 5], &[7, 8]], None);
    let mut path = RoutePath::default();
    for ordinal in [1, 2, 4, 5, 3] {
        assert_eq!(tree.through(&mut path, ordinal), Ok(Some(route(ordinal))));
    }
    assert_eq!(tree.loads, 2, "root and leaf, once");
    assert_eq!(tree.through(&mut path, 8), Ok(Some(route(8))));
    assert_eq!(tree.loads, 3, "only the other leaf");
    for ordinal in [1, 2, 4, 5, 3] {
        tree.fresh(ordinal).unwrap();
    }
    assert_eq!(
        tree.loads, 13,
        "a fresh descent loads root and leaf every time"
    );
}

#[test]
fn a_failed_load_refuses_as_a_fresh_descent_does_and_keeps_the_path_sound() {
    let mut tree = Tree::new(&[&[1, 2], &[5, 7]], None);
    let mut path = RoutePath::default();
    assert_eq!(tree.through(&mut path, 2), Ok(Some(route(2))));
    tree.failing = Some(3);
    assert_eq!(tree.through(&mut path, 7), Err(3));
    assert_eq!(tree.fresh(7), Err(3));
    assert_eq!(tree.through(&mut path, 1), Ok(Some(route(1))));
    tree.failing = None;
    assert_eq!(tree.through(&mut path, 7), Ok(Some(route(7))));
    assert_path_matches_fresh(&mut tree, &(1..=8).collect::<Vec<_>>());
}
