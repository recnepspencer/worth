//! `locate_along`: a record inside the window of the path's last descent is
//! answered from the held leaf, every answer equal to a fresh descent's.
//! Mirrors `specs/lean/route_leaf_window/RouteLeafWindow.lean`.
use super::*;

impl Tree {
    fn along(
        &mut self,
        path: &mut RoutePath,
        ordinal: u64,
    ) -> Result<Option<CurrentPhysicalRecordPlacement>, u64> {
        let root = Some(self.root);
        locate_along(
            path,
            root,
            id(ordinal),
            &mut Default::default(),
            |reference, _| self.load(reference).map(Arc::new),
        )
    }
}

/// Every order of every probe answers along a windowed path exactly as a
/// fresh descent does.
fn assert_along_matches_fresh(tree: &mut Tree, probes: &[u64]) {
    let orders = [
        probes.to_vec(),
        probes.iter().rev().copied().collect(),
        probes
            .iter()
            .step_by(3)
            .chain(probes.iter().skip(1).step_by(3))
            .chain(probes.iter().skip(2).step_by(3))
            .copied()
            .collect::<Vec<_>>(),
    ];
    for order in orders {
        let mut path = RoutePath::default();
        for &ordinal in &order {
            assert_eq!(
                tree.along(&mut path, ordinal),
                tree.fresh(ordinal),
                "record {ordinal} in {order:?}"
            );
        }
    }
}

#[test]
fn a_windowed_path_answers_every_record_exactly_as_a_fresh_descent() {
    let mut tree = Tree::new(&[&[2, 3, 5], &[7, 8, 9], &[11, 13]], None);
    assert_along_matches_fresh(&mut tree, &(1..=15).collect::<Vec<_>>());
    let mut tree = Tree::new(&[&[1, 2, 3, 4, 5]], None);
    assert_along_matches_fresh(&mut tree, &(1..=7).collect::<Vec<_>>());
}

/// Replayed by `vector_wide_leaf` in the Lean model: the window is the
/// references' common range, never the leaf's own, so a leaf wider than its
/// root reference does not route what the descent cannot reach.
#[test]
fn a_leaf_wider_than_its_root_reference_answers_only_inside_the_root_range() {
    let mut tree = Tree::new(&[&[2, 3], &[6, 8, 9]], Some((2, 7)));
    let mut path = RoutePath::default();
    assert_eq!(tree.along(&mut path, 6), Ok(Some(route(6))));
    assert_eq!(tree.along(&mut path, 8), Ok(None));
    assert_eq!(tree.along(&mut path, 9), Ok(None));
    assert_along_matches_fresh(&mut tree, &(1..=10).collect::<Vec<_>>());
}

/// A two-level tree whose mid-level child reference is narrower than its
/// leaf: the window intersects every level, the root's included.
#[test]
fn the_window_intersects_every_reference_of_a_deep_descent() {
    let leaf = |block: u64, ordinals: &[u64]| {
        let entries = ordinals.iter().copied().map(route).collect();
        PhysicalRootRoutingBlock::leaf(TREE, 1, block, entries, CAPACITY).unwrap()
    };
    let reference = |block, level, first, last| {
        ManifestBlockReference::new(1, block, level, 0, id(first), id(last)).unwrap()
    };
    let mut blocks = BTreeMap::new();
    blocks.insert(4, leaf(4, &[1, 2, 3, 4, 5, 6]));
    blocks.insert(5, leaf(5, &[10, 11]));
    let narrow = vec![reference(4, 0, 1, 6)];
    let mid = PhysicalRootRoutingBlock::branch(TREE, 1, 2, 1, narrow, CAPACITY).unwrap();
    let other = vec![reference(5, 0, 10, 11)];
    let mid_other = PhysicalRootRoutingBlock::branch(TREE, 1, 3, 1, other, CAPACITY).unwrap();
    let children = vec![reference(2, 1, 2, 4), reference(3, 1, 10, 11)];
    let root_block = PhysicalRootRoutingBlock::branch(TREE, 1, 1, 2, children, CAPACITY).unwrap();
    blocks.extend([(2, mid), (3, mid_other), (1, root_block)]);
    let mut tree = Tree {
        blocks,
        root: reference(1, 2, 1, 11),
        failing: None,
        loads: 0,
    };
    let mut path = RoutePath::default();
    assert_eq!(tree.along(&mut path, 3), Ok(Some(route(3))));
    assert_eq!(
        tree.along(&mut path, 5),
        Ok(None),
        "outside the mid reference"
    );
    assert_eq!(tree.fresh(5), Ok(None));
    assert_along_matches_fresh(&mut tree, &(1..=12).collect::<Vec<_>>());
}

/// The records of one leaf load root and leaf once and descend once: later
/// records of the window touch neither the loader nor a branch.
#[test]
fn records_inside_the_window_descend_once_and_count_only_the_leaf_search() {
    let mut tree = Tree::new(&[&[1, 2, 3, 4, 5], &[7, 8]], None);
    let mut path = RoutePath::default();
    let root = Some(tree.root);
    let mut counters = ManifestDiscoveryCounterSnapshot::default();
    let mut descents = 0;
    for ordinal in [1, 2, 3, 4, 5] {
        let found = locate_along(
            &mut path,
            root,
            id(ordinal),
            &mut counters,
            |reference, _| {
                descents += usize::from(reference.level() == 1);
                tree.load(reference).map(Arc::new)
            },
        );
        assert_eq!(found, Ok(Some(route(ordinal))));
    }
    assert_eq!((tree.loads, descents), (2, 1), "root and leaf, once");
    let windowed = counters.comparisons();
    let mut fresh = ManifestDiscoveryCounterSnapshot::default();
    let mut blocks = Fresh {
        tree: &mut tree,
        current: None,
    };
    for ordinal in [1, 2, 3, 4, 5] {
        locate_through(&mut blocks, root, id(ordinal), &mut fresh).unwrap();
    }
    assert!(
        windowed < fresh.comparisons(),
        "{windowed} vs {}",
        fresh.comparisons()
    );
}

/// A failed descent leaves no window: the next record descends again and
/// answers as a fresh descent does.
#[test]
fn a_failed_load_clears_the_window_and_later_records_descend() {
    let mut tree = Tree::new(&[&[1, 2], &[5, 7]], None);
    let mut path = RoutePath::default();
    assert_eq!(tree.along(&mut path, 2), Ok(Some(route(2))));
    tree.failing = Some(3);
    assert_eq!(tree.along(&mut path, 7), Err(3));
    assert_eq!(path.window, None);
    assert_eq!(tree.along(&mut path, 5), Err(3));
    tree.failing = None;
    assert_eq!(tree.along(&mut path, 7), Ok(Some(route(7))));
    assert_eq!(tree.along(&mut path, 1), Ok(Some(route(1))));
    assert_along_matches_fresh(&mut tree, &(1..=8).collect::<Vec<_>>());
}

/// A descent ending at a branch with no child for the record leaves no
/// window, so a record of the gap never reads a stale leaf.
#[test]
fn a_record_between_children_leaves_no_window() {
    let mut tree = Tree::new(&[&[1, 2], &[7, 8]], None);
    let mut path = RoutePath::default();
    assert_eq!(tree.along(&mut path, 2), Ok(Some(route(2))));
    assert!(path.window.is_some());
    assert_eq!(tree.along(&mut path, 5), Ok(None));
    assert_eq!(path.window, None);
    assert_eq!(tree.along(&mut path, 8), Ok(Some(route(8))));
}

/// A window answers only under the root its descent started from: the same
/// path asked under another root descends from that root.
#[test]
fn a_window_never_answers_under_another_root() {
    let mut tree = Tree::new(&[&[1, 2, 3, 4, 5], &[7, 8]], None);
    let mut path = RoutePath::default();
    assert_eq!(tree.along(&mut path, 2), Ok(Some(route(2))));
    let narrower = ManifestBlockReference::new(1, 1, 1, 0, id(1), id(2)).unwrap();
    tree.root = narrower;
    assert_eq!(tree.along(&mut path, 4), Ok(None), "outside the new root");
    assert_eq!(tree.fresh(4), Ok(None));
    assert_eq!(tree.along(&mut path, 1), Ok(Some(route(1))));
}
