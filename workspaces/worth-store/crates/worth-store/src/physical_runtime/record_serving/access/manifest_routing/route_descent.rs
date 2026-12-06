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
//!
//! A path also keeps the window of its last descent (`LeafWindow`): the
//! common range of every reference that descent visited. Admitted siblings
//! are strictly ordered and disjoint, so each branch hands every record of
//! that range to the child the descent took; `locate_along` answers such a
//! record from the held leaf without visiting a branch, trying the entry
//! after the last one it found before one leaf search
//! (`specs/lean/route_leaf_window`). The sorted records of one page then
//! cost O(depth log branch + k) instead of O(k depth log branch).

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
    descend(blocks, root, record, counters).map(|(placement, _)| placement)
}

/// The one descent: its answer, and its window when it ended at a leaf.
fn descend<Blocks: RouteBlocks>(
    blocks: &mut Blocks,
    root: Option<ManifestBlockReference>,
    record: PersistedRecordIdentity,
    counters: &mut ManifestDiscoveryCounterSnapshot,
) -> Result<(Option<CurrentPhysicalRecordPlacement>, Option<LeafWindow>), Blocks::Failure> {
    let Some(mut reference) = root.filter(|root| root.contains(record)) else {
        return Ok((None, None));
    };
    let mut window = LeafWindow {
        first: reference.first(),
        last: reference.last(),
        depth: 0,
        next: 0,
    };
    loop {
        let child = match blocks.block(window.depth, reference, counters)? {
            PhysicalRootRoutingBlock::Leaf { entries, .. } => {
                let (result, comparisons) =
                    binary_search_by(entries, |entry| entry.record().cmp(&record));
                counters.observe_comparisons(comparisons);
                window.next = result.map_or_else(|index| index, |index| index + 1);
                return Ok((result.ok().map(|index| entries[index]), Some(window)));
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
            return Ok((None, None));
        };
        window.first = window.first.max(child.first());
        window.last = window.last.min(child.last());
        window.depth += 1;
        reference = child;
    }
}

/// The route a decoded leaf holds for `record`, trying the entry at `next`
/// before one binary search, and the entry after it for the next record.
/// Admitted leaf records strictly increase, so an equal entry is the one the
/// search finds (`lookupAt_eq_lookup`). O(1) for consecutive records.
fn leaf_route_at(
    entries: &[CurrentPhysicalRecordPlacement],
    record: PersistedRecordIdentity,
    next: usize,
    counters: &mut ManifestDiscoveryCounterSnapshot,
) -> (Option<CurrentPhysicalRecordPlacement>, usize) {
    if let Some(entry) = entries.get(next).filter(|entry| entry.record() == record) {
        counters.observe_comparisons(1);
        return (Some(*entry), next + 1);
    }
    let (result, comparisons) = binary_search_by(entries, |entry| entry.record().cmp(&record));
    counters.observe_comparisons(comparisons);
    match result {
        Ok(index) => (Some(entries[index]), index + 1),
        Err(index) => (None, index),
    }
}

/// `locate_through` along `path`: a record inside the window of the path's
/// last descent is answered by the leaf that descent held, and any other
/// record descends, loading only the levels whose reference changed. Answers
/// equal `locate_through` for every admitted tree (`windowed_eq_descent`): a
/// window answers only under the root its descent started from. A windowed
/// answer counts only its leaf search.
pub(super) fn locate_along<Failure>(
    path: &mut RoutePath,
    root: Option<ManifestBlockReference>,
    record: PersistedRecordIdentity,
    counters: &mut ManifestDiscoveryCounterSnapshot,
    load: impl FnMut(
        ManifestBlockReference,
        &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<Arc<PhysicalRootRoutingBlock>, Failure>,
) -> Result<Option<CurrentPhysicalRecordPlacement>, Failure> {
    if let Some(placement) = root.and_then(|root| path.answer_in_window(root, record, counters)) {
        return Ok(placement);
    }
    path.window = None;
    let mut blocks = AlongPath {
        path: &mut *path,
        load,
    };
    let (placement, window) = descend(&mut blocks, root, record, counters)?;
    path.window = window;
    Ok(placement)
}

/// The records whose descent visits exactly the references of the last
/// one, ending at the leaf held at `depth`: `first..=last` is the common
/// range of every reference visited, the root's included. `next` is the
/// leaf entry after the last one answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LeafWindow {
    first: PersistedRecordIdentity,
    last: PersistedRecordIdentity,
    depth: usize,
    next: usize,
}

/// The decoded blocks of the last descent, one per level from the root, and
/// that descent's window when it ended at a leaf.
#[derive(Default)]
pub(super) struct RoutePath {
    levels: Vec<(ManifestBlockReference, Arc<PhysicalRootRoutingBlock>)>,
    window: Option<LeafWindow>,
}

impl RoutePath {
    /// The held leaf's answer for `record`, when the window of a descent
    /// from `root` holds it.
    fn answer_in_window(
        &mut self,
        root: ManifestBlockReference,
        record: PersistedRecordIdentity,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Option<Option<CurrentPhysicalRecordPlacement>> {
        let window = self.window.as_mut()?;
        if record < window.first || window.last < record || self.levels.first()?.0 != root {
            return None;
        }
        let PhysicalRootRoutingBlock::Leaf { entries, .. } = &*self.levels.get(window.depth)?.1
        else {
            return None;
        };
        let (placement, next) = leaf_route_at(entries, record, window.next, counters);
        window.next = next;
        Some(placement)
    }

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

/// Levels read from a route path, loaded when its reference changed.
struct AlongPath<'path, Load> {
    path: &'path mut RoutePath,
    load: Load,
}

impl<Failure, Load> RouteBlocks for AlongPath<'_, Load>
where
    Load: FnMut(
        ManifestBlockReference,
        &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<Arc<PhysicalRootRoutingBlock>, Failure>,
{
    type Failure = Failure;

    fn block(
        &mut self,
        depth: usize,
        reference: ManifestBlockReference,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<&PhysicalRootRoutingBlock, Failure> {
        let load = &mut self.load;
        self.path
            .block(depth, reference, || load(reference, counters))
    }
}

#[cfg(test)]
#[path = "route_descent/tests.rs"]
mod tests;
