//! The one descent from a routing root to the placement of a record.
//!
//! `ManifestReader::locate` descends through freshly loaded blocks. A caller
//! resolving several records under the same root instead keeps a
//! `RoutePath`: the decoded block of each level of its last descent. A level
//! whose block reference is the one the next descent needs is answered from
//! the path; any other level is loaded and replaces the path from that level
//! down. The descent is identical in both cases, so a path never changes an
//! answer, for any admitted tree. It only removes reloads: consecutive
//! records under one leaf load each block of their path once instead of once
//! per record. A level holds the shared decoded block the reader returned,
//! so keeping it copies nothing.

use std::sync::Arc;

use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, ManifestBlockReference, PersistedRecordIdentity,
    PhysicalRootRoutingBlock,
};

use super::super::counted_search::{binary_search_by, partition_point};
use super::ManifestDiscoveryCounterSnapshot;

/// Where a descent reads the block of each level.
pub(super) trait RouteBlocks {
    type Failure;

    /// The decoded block `reference` names, at `depth` of the descent.
    fn block(
        &mut self,
        depth: usize,
        reference: ManifestBlockReference,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<&PhysicalRootRoutingBlock, Self::Failure>;
}

/// The placement routing `record` under `root`, or `None` when no leaf
/// routes it.
pub(super) fn locate_through<Blocks: RouteBlocks>(
    blocks: &mut Blocks,
    root: Option<ManifestBlockReference>,
    record: PersistedRecordIdentity,
    counters: &mut ManifestDiscoveryCounterSnapshot,
) -> Result<Option<CurrentPhysicalRecordPlacement>, Blocks::Failure> {
    let Some(mut reference) = root.filter(|root| root.contains(record)) else {
        return Ok(None);
    };
    let mut depth = 0;
    loop {
        let child = match blocks.block(depth, reference, counters)? {
            PhysicalRootRoutingBlock::Leaf { entries, .. } => {
                let (result, comparisons) =
                    binary_search_by(entries, |entry| entry.record().cmp(&record));
                counters.observe_comparisons(comparisons);
                return Ok(result.ok().map(|index| entries[index]));
            }
            PhysicalRootRoutingBlock::Branch { children, .. } => {
                let (index, comparisons) = partition_point(children, |child| child.last() < record);
                counters.observe_comparisons(comparisons);
                children
                    .get(index)
                    .copied()
                    .filter(|child| child.contains(record))
            }
        };
        let Some(child) = child else {
            return Ok(None);
        };
        reference = child;
        depth += 1;
    }
}

/// The decoded blocks of the last descent, one per level from the root.
#[derive(Default)]
pub(super) struct RoutePath {
    levels: Vec<(ManifestBlockReference, Arc<PhysicalRootRoutingBlock>)>,
}

impl RoutePath {
    /// The block at `depth`: the path's own when it holds `reference` there,
    /// otherwise `load`ed, replacing the path from `depth` down.
    pub(super) fn block<Failure>(
        &mut self,
        depth: usize,
        reference: ManifestBlockReference,
        load: impl FnOnce() -> Result<Arc<PhysicalRootRoutingBlock>, Failure>,
    ) -> Result<&PhysicalRootRoutingBlock, Failure> {
        debug_assert!(depth <= self.levels.len());
        let held = self
            .levels
            .get(depth)
            .is_some_and(|(held, _)| *held == reference);
        if !held {
            let block = load()?;
            self.levels.truncate(depth);
            self.levels.push((reference, block));
        }
        Ok(&self.levels[depth].1)
    }
}

#[cfg(test)]
#[path = "route_descent/tests.rs"]
mod tests;
