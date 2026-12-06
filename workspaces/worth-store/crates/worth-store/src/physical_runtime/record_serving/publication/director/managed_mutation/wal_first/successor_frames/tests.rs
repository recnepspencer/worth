use super::*;

#[test]
fn a_split_at_every_level_of_a_deep_tree_is_admitted_in_the_bound() {
    // Leaf and eleven internal levels can split before writing the new
    // root's two children and their parent.
    let one = RoutedKeys {
        anywhere: 1,
        past_last: 0,
    };
    assert_eq!(path_rewrite(12, 64, one, 64).frames(64), 2 * 12 + 3);
    let none = RoutedKeys {
        anywhere: 0,
        past_last: 0,
    };
    // The root is rewritten even when no key reaches it.
    assert_eq!(path_rewrite(12, 64, none, 64).frames(64), 1);
}

#[test]
fn keys_past_the_last_key_share_the_rightmost_path() {
    // A checkpoint compaction batch: 667 records appended past a level-2 tree
    // beside 20 rewritten routes. Each level holds 21 touched paths, 20 extra
    // blocks and the rightmost path's 11 then 1 new blocks; the root gains at
    // most 21 entries and may split once.
    let keys = RoutedKeys {
        anywhere: 20,
        past_last: 667,
    };
    let path = path_rewrite(2, 64, keys, 64);
    assert_eq!(path.below_root, (21 + 20 + 11) + (21 + 20 + 1));
    assert_eq!(path.frames(64), 94 + 3);
}

#[test]
fn a_possible_root_overflow_below_the_next_boundary_charges_the_repack() {
    let tail = RoutedKeys {
        anywhere: 0,
        past_last: 3,
    };
    let tree = |root_entries| LiveTree {
        level: 1,
        entries: 10,
        root_entries,
    };
    // A full root may overflow while 13 entries still fit in height 1.
    assert_eq!(
        canonical_tree_frames(tree(4), 4, tail, 3, false),
        (packed_frames(13, 4), true)
    );
    // A root of three entries gains one and keeps its height.
    assert!(!canonical_tree_frames(tree(3), 4, tail, 3, false).1);
}

#[test]
fn crossing_the_next_capacity_power_forces_the_canonical_height() {
    // 16 entries fill height 1 at capacity 4; the 17th needs height 2, the
    // only height the rewrite can reach.
    let full = LiveTree {
        level: 1,
        entries: 16,
        root_entries: 4,
    };
    let tail = RoutedKeys {
        anywhere: 0,
        past_last: 1,
    };
    assert!(!canonical_tree_frames(full, 4, tail, 1, false).1);
}

#[test]
fn drops_charge_the_repack_below_a_leaf_root() {
    let keys = RoutedKeys {
        anywhere: 1,
        past_last: 0,
    };
    let deep = LiveTree {
        level: 1,
        entries: 10,
        root_entries: 1,
    };
    assert!(canonical_tree_frames(deep, 4, keys, 0, true).1);
    let leaf = LiveTree {
        level: 0,
        entries: 3,
        root_entries: 3,
    };
    assert!(!canonical_tree_frames(leaf, 4, keys, 0, true).1);
}

/// An executable model of the copy-on-write routing rewrite
/// (`manifest_routing/planner`): sorted keys are assigned to the first child
/// whose last key is not below them, or the last child; every rewritten
/// block is chunked by capacity; a noncanonical result is repacked.
#[derive(Clone, Debug)]
enum Node {
    Leaf(Vec<u64>),
    Branch(Vec<Node>),
}

impl Node {
    fn last(&self) -> u64 {
        match self {
            Node::Leaf(keys) => *keys.last().unwrap(),
            Node::Branch(children) => children.last().unwrap().last(),
        }
    }

    fn level(&self) -> u16 {
        match self {
            Node::Leaf(_) => 0,
            Node::Branch(children) => children[0].level() + 1,
        }
    }

    fn entries(&self) -> u64 {
        match self {
            Node::Leaf(keys) => keys.len() as u64,
            Node::Branch(children) => children.iter().map(Node::entries).sum(),
        }
    }

    fn width(&self) -> u64 {
        match self {
            Node::Leaf(keys) => keys.len() as u64,
            Node::Branch(children) => children.len() as u64,
        }
    }
}

fn chunk(nodes: Vec<Node>, capacity: usize, written: &mut u64) -> Vec<Node> {
    let out: Vec<Node> = nodes
        .chunks(capacity)
        .map(|chunk| Node::Branch(chunk.to_vec()))
        .collect();
    *written += out.len() as u64;
    out
}

fn rewrite(node: &Node, keys: &[(u64, bool)], capacity: usize, written: &mut u64) -> Vec<Node> {
    match node {
        Node::Leaf(entries) => {
            let mut merged: std::collections::BTreeSet<u64> = entries.iter().copied().collect();
            for &(key, dropped) in keys {
                if dropped {
                    merged.remove(&key);
                } else {
                    merged.insert(key);
                }
            }
            let merged: Vec<u64> = merged.into_iter().collect();
            let out: Vec<Node> = merged
                .chunks(capacity)
                .map(|keys| Node::Leaf(keys.to_vec()))
                .collect();
            *written += out.len() as u64;
            out
        }
        Node::Branch(children) => {
            let mut assigned = vec![Vec::new(); children.len()];
            for &(key, dropped) in keys {
                let index = children.partition_point(|child| child.last() < key);
                assigned[index.min(children.len() - 1)].push((key, dropped));
            }
            let mut rewritten = Vec::new();
            for (child, keys) in children.iter().zip(&assigned) {
                if keys.is_empty() {
                    rewritten.push(child.clone());
                } else {
                    rewritten.extend(rewrite(child, keys, capacity, written));
                }
            }
            chunk(rewritten, capacity, written)
        }
    }
}

/// The frames the planner stages and the successor tree it publishes.
fn successor(root: &Node, keys: &[(u64, bool)], capacity: usize) -> (u64, Option<Node>) {
    let mut written = 0;
    let mut roots = rewrite(root, keys, capacity, &mut written);
    while roots.len() > 1 {
        roots = chunk(roots, capacity, &mut written);
    }
    let entries = roots.first().map_or(0, Node::entries);
    let canonical = required_tree_level(entries, capacity as u16);
    if roots.first().map(Node::level) == canonical {
        return (written, roots.pop());
    }
    let mut repacked = 0;
    (
        repacked,
        packed(root_keys(root, keys), capacity, &mut repacked),
    )
}

fn root_keys(root: &Node, keys: &[(u64, bool)]) -> Vec<u64> {
    fn collect(node: &Node, out: &mut std::collections::BTreeSet<u64>) {
        match node {
            Node::Leaf(keys) => out.extend(keys),
            Node::Branch(children) => children.iter().for_each(|child| collect(child, out)),
        }
    }
    let mut all = std::collections::BTreeSet::new();
    collect(root, &mut all);
    for &(key, dropped) in keys {
        if dropped {
            all.remove(&key);
        } else {
            all.insert(key);
        }
    }
    all.into_iter().collect()
}

fn packed(keys: Vec<u64>, capacity: usize, written: &mut u64) -> Option<Node> {
    let mut level: Vec<Node> = keys
        .chunks(capacity)
        .map(|keys| Node::Leaf(keys.to_vec()))
        .collect();
    *written += level.len() as u64;
    while level.len() > 1 {
        level = chunk(level, capacity, written);
    }
    level.pop()
}

#[test]
fn the_bound_covers_every_modelled_rewrite_and_charges_every_repack() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below.max(1)
    };
    for case in 0..3_000 {
        let capacity = 2 + next(4) as usize;
        let mut tree = packed(
            (1..=1 + next(60)).map(|key| key * 8).collect(),
            capacity,
            &mut 0,
        )
        .unwrap();
        // Middle inserts leave underfull blocks the next rewrite starts from.
        for _ in 0..next(4) {
            let insert: Vec<(u64, bool)> = (0..1 + next(6))
                .map(|_| (1 + next(tree.last() + 8), false))
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_iter()
                .collect();
            tree = successor(&tree, &insert, capacity).1.unwrap();
        }
        let (last, entries) = (tree.last(), tree.entries());
        let with_drops = case % 5 == 0;
        let mut keys = std::collections::BTreeMap::new();
        for _ in 0..next(12) {
            keys.insert(1 + next(last), false);
        }
        for step in 0..next(3 * capacity as u64 * capacity as u64) {
            keys.insert(last + 1 + step, false);
        }
        if with_drops {
            for key in root_keys(&tree, &[]).into_iter().step_by(3) {
                keys.insert(key, true);
            }
        }
        let keys: Vec<(u64, bool)> = keys.into_iter().collect();
        let (staged, _) = successor(&tree, &keys, capacity);
        let past_last = keys.iter().filter(|(key, _)| *key > last).count() as u64;
        let routed = RoutedKeys {
            anywhere: keys.len() as u64 - past_last,
            past_last,
        };
        let repacked = {
            let mut written = 0;
            let mut roots = rewrite(&tree, &keys, capacity, &mut written);
            while roots.len() > 1 {
                roots = chunk(roots, capacity, &mut written);
            }
            let after = roots.first().map_or(0, Node::entries);
            roots.first().map(Node::level) != required_tree_level(after, capacity as u16)
        };
        let routes = keys.iter().filter(|(_, dropped)| !dropped).count() as u64;
        for root_entries in [capacity as u64, tree.width()] {
            let live = LiveTree {
                level: tree.level(),
                entries,
                root_entries,
            };
            let (frames, charged) =
                canonical_tree_frames(live, capacity as u64, routed, routes, with_drops);
            assert!(frames >= staged, "case {case}: {frames} < {staged}");
            assert!(charged || !repacked, "case {case}: an uncharged repack");
        }
    }
}

#[test]
fn a_segment_removal_only_projection_admits_its_membership_frames_in_the_bound() {
    use crate::physical_runtime::{
        AdmittedPhysicalRecordFormat, ManifestEntryCapacity, PhysicalRecordFormatDeclaration,
        PhysicalRecordPlacementPolicy,
    };
    use std::num::NonZeroU64;
    use worth_store_physical_format::{
        ManifestBlockReference, PersistedRecordIdentity, PhysicalPageId, PhysicalSegmentId,
        SegmentManifestBlockReference, SegmentPageKey,
    };

    let key = SegmentPageKey::new(
        PhysicalSegmentId::from_raw(1).unwrap(),
        PhysicalPageId::from_raw(1).unwrap(),
    );
    let routing_root = ManifestBlockReference::new(
        1,
        1,
        1,
        1,
        PersistedRecordIdentity::new([1; 16], 1).unwrap(),
        PersistedRecordIdentity::new([1; 16], 65).unwrap(),
    )
    .unwrap();
    let segment_root = SegmentManifestBlockReference::new(1, 1, 1, 1, key, key).unwrap();
    let root = DurablePhysicalRootManifest::builder(1, 1, 64, 1)
        .record_count(65)
        .next_block(2)
        .next_segment_block(2)
        .routing_root(Some(routing_root))
        .segment_root(Some(segment_root))
        .admit()
        .unwrap();
    let free =
        DurableFreeSpaceManifestHeader::new(1, 1, 64, 4, 0, 1, 1, 1, 1, 65_536, 4_096, 1, None)
            .unwrap();
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    let placement = PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap();
    let mut planned = PreparedPhysicalRootProjection::record_less(
        root.clone(),
        placement,
        NonZeroU64::new(4_096).unwrap(),
    );
    let unread = RoutingRootFanout::Unread;
    let baseline = bound(&root, &free, &planned, unread).frames;
    assert!(baseline < u64::MAX, "the capacities match: the bound is finite");
    planned.segment_removals.insert(key);
    let removal = RoutedKeys {
        anywhere: 1,
        past_last: 0,
    };
    assert_eq!(
        bound(&root, &free, &planned, unread).frames,
        baseline + path_rewrite(1, 64, removal, 64).frames(64),
        "empty-generation segment removals must charge segment-membership frames"
    );
}
