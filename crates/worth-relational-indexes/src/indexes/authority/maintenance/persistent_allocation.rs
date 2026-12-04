//! Live node credit for one persistent map and its edited buckets.
use super::work::MaintenanceWork;
use crate::contracts::indexes::data::entry_map::{
    DerivedIndexRows, DerivedIndexRowsOwnerPort as _,
};
use crate::contracts::indexes::data::maintenance::DerivedIndexMaintenanceDenialKind as Denial;
use std::{collections::BTreeMap, mem::size_of, sync::Arc};

#[derive(Default)]
pub(super) struct MapAllocation {
    nodes: usize,
    prepaid: bool,
}
impl MapAllocation {
    pub(super) fn prepaid() -> Self {
        Self {
            nodes: 0,
            prepaid: true,
        }
    }
    pub(super) fn prepare_key<K>(&self, work: &mut MaintenanceWork) -> Result<(), Denial> {
        work.prepare(
            0,
            if self.prepaid {
                0
            } else {
                (worth_foundational::allocation_layout::arc_bytes::<K>().expect("sized Arc layout"))
                    as u64
            },
        )
    }

    pub(super) fn prepare<K: Ord + Clone, R: Clone>(
        &mut self,
        keys: usize,
        width: usize,
        work: &mut MaintenanceWork,
    ) -> Result<(), Denial> {
        let (path, node) = persistent_map_path_bytes::<K, R>(keys)?;
        // im 15 B-tree nodes have at least 31 keys except the root. All live
        // copied nodes fit that population plus one mutation path; reuse this
        // credit rather than charging the same uniquely owned path again.
        let live = keys
            .div_ceil(31)
            .checked_add(2)
            .and_then(|n| n.checked_add(path))
            .ok_or(Denial::WorkBudgetExceeded)?;
        let next = self
            .nodes
            .checked_add(path)
            .ok_or(Denial::WorkBudgetExceeded)?
            .min(live)
            .max(self.nodes);
        let bytes = if self.prepaid {
            0
        } else {
            (next - self.nodes)
                .checked_mul(node)
                .ok_or(Denial::WorkBudgetExceeded)?
        };
        work.lookup(keys, width)?;
        work.prepare((path * 64) as u64, bytes as u64)?;
        self.nodes = next;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct RowAllocation {
    bytes: usize,
    prepaid: bool,
}
impl RowAllocation {
    pub(super) fn prepaid() -> Self {
        Self {
            bytes: 0,
            prepaid: true,
        }
    }
    pub(super) fn prepare<R>(
        &mut self,
        rows: &DerivedIndexRows<R>,
        insert: bool,
        work: &mut MaintenanceWork,
    ) -> Result<(), Denial> {
        let length = rows
            .len()
            .checked_add(usize::from(insert))
            .ok_or(Denial::WorkBudgetExceeded)?;
        let (path, whole) = row_copy_bounds::<R>(length, rows.is_inline())?;
        let next = self
            .bytes
            .checked_add(path)
            .ok_or(Denial::WorkBudgetExceeded)?
            .min(whole)
            .max(self.bytes);
        let bytes = (next - self.bytes)
            .checked_add(if insert {
                worth_foundational::allocation_layout::arc_bytes::<R>().expect("sized Arc layout")
            } else {
                0
            })
            .ok_or(Denial::WorkBudgetExceeded)?;
        work.prepare(
            (if path == 0 {
                0
            } else {
                64 * path_height(length)
            }) as u64,
            if self.prepaid { 0 } else { bytes as u64 },
        )?;
        self.bytes = next;
        Ok(())
    }
}

// Single vectors own one Chunk<Arc<R>>: 64 Arc slots, the Chunk's two
// offsets, and the allocating Arc's two counts. Full RRB trees additionally
// own 64-entry branch chunks and size tables (332 machine words per branch).
pub fn row_copy_bounds<R>(length: usize, inline: bool) -> Result<(usize, usize), Denial> {
    let capacity = sized_chunks::InlineArray::<Arc<R>, im::vector::Rrb<Arc<R>>>::CAPACITY;
    if inline && length <= capacity {
        return Ok((0, 0));
    }
    let leaf = worth_foundational::allocation_layout::arc_bytes::<sized_chunks::Chunk<Arc<R>>>()
        .expect("sized Arc layout");
    if length <= 64 {
        return Ok((leaf, leaf));
    }
    let height = path_height(length);
    let branch = 332 * size_of::<usize>();
    // RRB append keeps non-fringe leaves at least half full. Four fringes
    // remain; branches cover the two middle trees and their fringe paths.
    let leaves = 2 * length.div_ceil(32) + 4;
    let branches = 2 * leaves.div_ceil(32) + 4 * height + 4;
    let whole = leaves
        .checked_mul(leaf)
        .and_then(|n| branches.checked_mul(branch).and_then(|b| n.checked_add(b)))
        .ok_or(Denial::WorkBudgetExceeded)?;
    let path = (5 * height + 4)
        .checked_mul(branch)
        .and_then(|n| n.checked_add(4 * leaf))
        .ok_or(Denial::WorkBudgetExceeded)?;
    Ok((path, whole))
}

pub(super) struct UngroupedAllocation<K> {
    pub(super) map: MapAllocation,
    rows: BTreeMap<K, RowAllocation>,
}
impl<K: Ord + Copy> UngroupedAllocation<K> {
    pub(super) fn new() -> Self {
        Self {
            map: MapAllocation::default(),
            rows: BTreeMap::new(),
        }
    }
    pub(super) fn row<R>(
        &mut self,
        key: K,
        rows: &DerivedIndexRows<R>,
        insert: bool,
        work: &mut MaintenanceWork,
    ) -> Result<(), Denial> {
        work.lookup(self.rows.len(), 1)?;
        if !self.rows.contains_key(&key) {
            work.ordered::<K, RowAllocation>(self.rows.len(), 1, 0)?;
        }
        self.rows
            .entry(key)
            .or_default()
            .prepare(rows, insert, work)
    }
}

pub(super) fn prepare_empty_map<K: Ord + Clone, R: Clone>(
    work: &mut MaintenanceWork,
) -> Result<(), Denial> {
    let (_, node) = persistent_map_path_bytes::<K, R>(0)?;
    work.lookup(0, 1)?;
    work.prepare(5 * 64, node as u64)
}

pub fn persistent_map_path_bytes<K: Ord + Clone, R: Clone>(
    keys: usize,
) -> Result<(usize, usize), Denial> {
    // im 15 copies a path, sibling and split/rebalance node at each level,
    // plus two roots: 3h+2. Each node has 64 Arc-key/vector pairs, 65 children,
    // four offsets and two Arc words. Key headers are paid per replacement.
    let node = size_of::<(Arc<K>, DerivedIndexRows<R>)>()
        .checked_mul(64)
        .and_then(|n| n.checked_add(size_of::<usize>() * 71))
        .ok_or(Denial::WorkBudgetExceeded)?;
    Ok((3 * path_height(keys) + 2, node))
}
// im uses 64-slot chunks. A non-root B-tree level is at least half full,
// so ceil(n/32) removes one worst-case level until the 64-slot root fits.
fn path_height(mut size: usize) -> usize {
    let mut levels = 1;
    while size > 64 {
        size = size.div_ceil(32);
        levels += 1;
    }
    levels
}

// Fresh maps have no shared path to copy. Reserve their complete output once,
// before the first edit; the already-funded empty root supplies one node.
pub(super) fn prepare_cold_grouped<K: Ord + Clone, R: Clone>(
    edits: &BTreeMap<K, Vec<super::entry_edits::PendingEdit<R>>>,
    work: &mut MaintenanceWork,
) -> Result<(), Denial> {
    work.prepare(edits.len() as u64, 0)?;
    let keys = edits.len();
    let (path, node) = persistent_map_path_bytes::<K, R>(keys)?;
    let nodes = keys.div_ceil(31) + 2 + path;
    let mut bytes = (nodes - 1)
        .checked_mul(node)
        .ok_or(Denial::WorkBudgetExceeded)?;
    for operations in edits.values() {
        let rows = operations.len();
        let (_, row_bytes) = row_copy_bounds::<R>(rows, true)?;
        let addition = Some(row_bytes)
            .and_then(|n| {
                rows.checked_mul(
                    worth_foundational::allocation_layout::arc_bytes::<R>()
                        .expect("sized Arc layout"),
                )
                .and_then(|payload| n.checked_add(payload))
            })
            .and_then(|n| {
                n.checked_add(
                    worth_foundational::allocation_layout::arc_bytes::<K>()
                        .expect("sized Arc layout"),
                )
            })
            .ok_or(Denial::WorkBudgetExceeded)?;
        bytes = bytes
            .checked_add(addition)
            .ok_or(Denial::WorkBudgetExceeded)?;
    }
    work.prepare(0, bytes as u64)
}
