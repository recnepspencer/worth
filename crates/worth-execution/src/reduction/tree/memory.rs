use std::{
    mem::size_of,
    sync::{Arc, OnceLock},
};

use worth_foundational::PartitionIdentity;

use crate::report::ChargedBytes;

use super::{
    construction::{Built, FrontierEvent, ShapeNode, SubtreeSpec},
    edit::{deletion_depth, search_depth},
    Link, Node, ReductionMetrics, ReductionTree,
};

/// Why an existing partition's edit memory bound cannot be computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReductionEditMemoryBoundError {
    /// The tree has no partition with this identity; no arithmetic was attempted.
    UnknownIdentity(PartitionIdentity),
    /// The edit's byte bound overflowed.
    Overflow,
}

/// Why a new partition's insert memory bound cannot be computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReductionInsertMemoryBoundError {
    /// The tree already holds this identity; no arithmetic was attempted.
    AlreadyPresent(PartitionIdentity),
    /// The insert's byte bound overflowed.
    Overflow,
}

impl<T: ChargedBytes, F> ChargedBytes for ReductionTree<T, F> {
    fn additional_charged_bytes(&self) -> u64 {
        self.root
            .as_ref()
            .map_or(0, |node| {
                node.retained_bytes
                    .expect("bounded tree has byte accounting")
            })
            .saturating_add(self.identity.additional_charged_bytes())
    }
}

impl<T, F> ReductionTree<T, F> {
    pub(crate) fn checked_subtree_result_bound(
        partitions: usize,
        max_value_bytes: u64,
    ) -> Option<u64> {
        node_ceiling::<T>(max_value_bytes)?.checked_mul(u64::try_from(partitions).ok()?)
    }

    /// Scratch and resulting tree bytes for checked full construction,
    /// excluding caller-owned inputs and captured reducer storage. Callers
    /// reserve this before executing. Three node sets cover the final tree
    /// and path-copy temporaries. The shape, monotone stack, evaluation stack,
    /// and completed-node slots are explicit. The BFS split plan, queue,
    /// bounded frontier, join list, and join-result map coexist with final
    /// nodes. Six value caps cover the parent join's canonical buffers and
    /// temporaries (including their proof objects); each parallel task reserves its own six caps separately.
    pub fn checked_build_memory_bound(partitions: usize, max_value_bytes: u64) -> Option<u64> {
        // Scheduled construction may hold one entry and one admitted input
        // cell for every frontier task; partitions bound the task count.
        let task_metrics = u64::try_from(size_of::<Option<OnceLock<ReductionMetrics>>>())
            .ok()?
            .checked_mul(u64::try_from(partitions).ok()?)?
            .checked_mul(2)?;
        Self::checked_serial_build_memory_bound(partitions, max_value_bytes)?
            .checked_add(task_metrics)
    }

    /// Checked caller-thread construction holds no scheduled task metric cells.
    /// Its shape and evaluation buffers otherwise have the same byte law.
    pub fn checked_serial_build_memory_bound(
        partitions: usize,
        max_value_bytes: u64,
    ) -> Option<u64> {
        let count = u64::try_from(partitions).ok()?;
        let entries = u64::try_from(size_of::<(PartitionIdentity, T)>())
            .ok()?
            .checked_mul(count)?;
        let shape = u64::try_from(size_of::<ShapeNode<T>>())
            .ok()?
            .checked_mul(count)?;
        let stack = u64::try_from(size_of::<usize>()).ok()?.checked_mul(count)?;
        let completed = u64::try_from(size_of::<Option<Built<T>>>())
            .ok()?
            .checked_mul(count)?;
        let traversal = u64::try_from(size_of::<(usize, bool)>())
            .ok()?
            .checked_mul(count)?
            .checked_mul(2)?;
        let frontier = u64::try_from(size_of::<SubtreeSpec>())
            .ok()?
            .checked_mul(count)?
            .checked_mul(3)?
            .checked_add(
                u64::try_from(size_of::<FrontierEvent>())
                    .ok()?
                    .checked_mul(count)?
                    .checked_mul(2)?,
            )?
            .checked_add(
                u64::try_from(size_of::<(SubtreeSpec, bool)>())
                    .ok()?
                    .checked_mul(count)?
                    .checked_mul(2)?,
            )?;
        let split_flags = count;
        // A BTreeMap node stores keys, child pointers, and allocator metadata.
        // This conservative per-entry ceiling covers its live join results.
        let join_map = 256_u64.checked_mul(count)?;
        node_ceiling::<T>(max_value_bytes)?
            .checked_mul(count)?
            .checked_mul(3)?
            .checked_add(entries)?
            .checked_add(shape)?
            .checked_add(stack)?
            .checked_add(completed)?
            .checked_add(traversal)?
            .checked_add(frontier)?
            .checked_add(split_flags)?
            .checked_add(join_map)?
            .checked_add(u64::try_from(size_of::<Arc<Node<T>>>() * 4).ok()?)?
            .checked_add(max_value_bytes.checked_mul(6)?)?
            .checked_add((6 * super::value_storage::CanonicalBytes::object_layout().size()) as u64)
    }

    /// Additional edit scratch beyond the retained tree and incoming value.
    /// Returns `UnknownIdentity` for absence or `Overflow` for arithmetic overflow.
    pub fn checked_update_memory_bound(
        &self,
        partition: PartitionIdentity,
        max_value_bytes: u64,
    ) -> Result<u64, ReductionEditMemoryBoundError> {
        let (depth, found) = search_depth(&self.root, partition);
        if !found {
            return Err(ReductionEditMemoryBoundError::UnknownIdentity(partition));
        }
        path_ceiling::<T>(depth, max_value_bytes).ok_or(ReductionEditMemoryBoundError::Overflow)
    }

    /// Additional edit scratch beyond the retained tree and incoming value.
    /// Returns `AlreadyPresent` for presence or `Overflow` for arithmetic overflow.
    pub fn checked_insert_memory_bound(
        &self,
        partition: PartitionIdentity,
        max_value_bytes: u64,
    ) -> Result<u64, ReductionInsertMemoryBoundError> {
        let (depth, found) = search_depth(&self.root, partition);
        if found {
            return Err(ReductionInsertMemoryBoundError::AlreadyPresent(partition));
        }
        let depth = depth
            .checked_add(1)
            .ok_or(ReductionInsertMemoryBoundError::Overflow)?;
        path_ceiling::<T>(depth, max_value_bytes).ok_or(ReductionInsertMemoryBoundError::Overflow)
    }

    /// Additional edit scratch beyond the retained tree. Includes the
    /// Cartesian merge path of the deleted node's children.
    /// Returns `UnknownIdentity` for absence or `Overflow` for arithmetic overflow.
    pub fn checked_delete_memory_bound(
        &self,
        partition: PartitionIdentity,
        max_value_bytes: u64,
    ) -> Result<u64, ReductionEditMemoryBoundError> {
        let depth = deletion_depth(&self.root, partition)
            .ok_or(ReductionEditMemoryBoundError::UnknownIdentity(partition))?;
        path_ceiling::<T>(depth, max_value_bytes).ok_or(ReductionEditMemoryBoundError::Overflow)
    }
}

pub(super) fn node_bytes<T: ChargedBytes>(
    value: &T,
    aggregate: &T,
    left: &Link<T>,
    right: &Link<T>,
) -> Option<u64> {
    let own = worth_foundational::allocation_layout::arc_bytes::<Node<T>>()?;
    u64::try_from(own)
        .ok()?
        .checked_add(value.additional_charged_bytes())?
        .checked_add(aggregate.additional_charged_bytes())?
        .checked_add(match left {
            None => 0,
            Some(node) => node.retained_bytes?,
        })?
        .checked_add(match right {
            None => 0,
            Some(node) => node.retained_bytes?,
        })
}

fn node_ceiling<T>(max_value_bytes: u64) -> Option<u64> {
    u64::try_from(worth_foundational::allocation_layout::arc_bytes::<Node<T>>()?)
        .ok()?
        .checked_add(max_value_bytes.checked_mul(4)?)?
        .checked_add((2 * super::value_storage::CanonicalBytes::object_layout().size()) as u64)
}

fn path_ceiling<T>(depth: usize, max_value_bytes: u64) -> Option<u64> {
    let staged = u64::try_from(depth).ok()?.checked_add(1)?.checked_mul(4)?;
    node_ceiling::<T>(max_value_bytes)?
        .checked_mul(staged)?
        .checked_add(max_value_bytes.checked_mul(6)?)?
        .checked_add((6 * super::value_storage::CanonicalBytes::object_layout().size()) as u64)
}

#[cfg(test)]
mod derived_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_scheduled_builds_reserve_frontier_metric_cells() {
        type Tree = ReductionTree<u64, fn(&u64, &u64) -> u64>;
        for partitions in [0, 1, 3, 8] {
            let serial = Tree::checked_serial_build_memory_bound(partitions, 8).unwrap();
            let cells =
                2 * partitions as u64 * size_of::<Option<OnceLock<ReductionMetrics>>>() as u64;
            assert_eq!(
                Tree::checked_build_memory_bound(partitions, 8).unwrap(),
                serial + cells
            );
        }
    }
}
