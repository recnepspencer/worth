//! Derived first-parent navigation over the catalog's admitted commit records.
use super::support::{effective_parent, is_retained};
use super::{
    CompositeHistoryCatalog, CompositeHistoryCatalogEntry, CompositeHistoryCatalogState,
    CompositeMergeBaseDenial as Denial, CompositeRuntimeWorldCommit,
};
use crate::identity::CompositeCommitIdentity;
use worth_runtime_world_history_dag::facade::joined_jump;

/// A first-parent coordinate. Depth counts original first-parent edges,
/// including ordinary positions spliced out by retirement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MainlinePoint {
    pub(crate) ordinal: u64,
    pub(crate) depth: u64,
}

#[derive(Debug, Default, Clone, Copy, Eq, PartialEq)]
pub(crate) struct MainlineIndex {
    pub(crate) depth: u64,
    pub(crate) jump: Option<MainlinePoint>,
    pub(crate) previous_provenance: Option<MainlinePoint>,
    pub(crate) last_merge: Option<MainlinePoint>,
}

impl MainlineIndex {
    pub(super) fn install(
        state: &CompositeHistoryCatalogState,
        entry: &CompositeHistoryCatalogEntry,
        parent: Option<(&CompositeCommitIdentity, usize)>,
    ) -> Self {
        let predecessor = parent.map(|(identity, distance)| {
            let parent = state.entries[identity].get().expect("installed parent");
            MainlinePredecessor {
                ordinal: identity.ordinal(),
                index: parent.mainline,
                records_provenance: parent.commit().ancestry().takes_no_fold(),
                distance: distance as u64,
            }
        });
        Self::successor(
            entry.identity().ordinal(),
            entry.commit().parent().merged_source().is_some(),
            predecessor,
            |ordinal| super::mainline::entry(state, ordinal).map(|at| at.mainline),
        )
        .expect("admitted first-parent depth")
    }

    pub(crate) fn successor(
        ordinal: u64,
        merges: bool,
        parent: Option<MainlinePredecessor>,
        indexed: impl FnOnce(u64) -> Option<MainlineIndex>,
    ) -> Option<Self> {
        let (depth, jump, previous_provenance, inherited_merge) = match parent {
            None => (0, None, None, None),
            Some(parent) => {
                let at = parent.index.point(parent.ordinal);
                let depth = at.depth.checked_add(parent.distance)?;
                let jump = if parent.distance == 1 {
                    jump_from(at, &parent.index, indexed)
                } else {
                    // A horizon splice is one retained edge with the recorded
                    // original distance. Later children can use it directly.
                    at
                };
                let previous = if parent.records_provenance {
                    Some(at)
                } else {
                    parent.index.previous_provenance
                };
                (depth, Some(jump), previous, parent.index.last_merge)
            }
        };
        let last_merge = if merges {
            Some(MainlinePoint { ordinal, depth })
        } else {
            inherited_merge
        };
        Some(Self {
            depth,
            jump,
            previous_provenance,
            last_merge,
        })
    }

    fn point(&self, ordinal: u64) -> MainlinePoint {
        MainlinePoint {
            ordinal,
            depth: self.depth,
        }
    }
}

/// A row checked against the exact World checkpoint parent and horizon.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CheckpointMainlineEntry {
    pub(crate) records_provenance: bool,
    pub(crate) parent: Option<(u64, u64)>,
    pub(crate) index: MainlineIndex,
}

pub(crate) struct MainlinePredecessor {
    pub(crate) ordinal: u64,
    pub(crate) index: MainlineIndex,
    pub(crate) records_provenance: bool,
    pub(crate) distance: u64,
}

/// Join two consecutive equal-length jumps and the new edge. On a dense
/// chain jump sizes are 1, 3, 7, ... and the remaining suffix is a skew-binary
/// decomposition. Insertion reads at most two predecessor indexes.
fn jump_from(
    parent: MainlinePoint,
    index: &MainlineIndex,
    indexed: impl FnOnce(u64) -> Option<MainlineIndex>,
) -> MainlinePoint {
    let Some(one) = index.jump else {
        return parent;
    };
    let Some(two) = indexed(one.ordinal).and_then(|entry| entry.jump) else {
        return parent;
    };
    if joined_jump(parent.depth, one.depth, two.depth) {
        two
    } else {
        parent
    }
}

pub(super) fn entry(
    state: &CompositeHistoryCatalogState,
    ordinal: u64,
) -> Option<&CompositeHistoryCatalogEntry> {
    let identity = state.by_ordinal.get(&ordinal)?;
    if !is_retained(state, identity) {
        return None;
    }
    state.entries.get(identity)?.get()
}

/// The first-parent LCA suffices when neither arm adds a merge edge above it.
/// Otherwise the full DAG owns the answer, including criss-cross bases.
pub(super) fn merge_base(
    state: &CompositeHistoryCatalogState,
    left: u64,
    right: u64,
) -> Option<(u64, usize)> {
    if left == right {
        return Some((left, 0));
    }
    if !state.retiring.is_empty() {
        return None;
    }
    let left_index = &entry(state, left)?.mainline;
    let right_index = &entry(state, right)?.mainline;
    let depth = left_index.depth.min(right_index.depth);
    let (mut left, left_steps) = at_depth(state, left, depth)?;
    let (mut right, right_steps) = at_depth(state, right, depth)?;
    let mut steps = left_steps + right_steps;
    while left != right {
        let one = entry(state, left)?;
        let other = entry(state, right)?;
        match (one.mainline.jump, other.mainline.jump) {
            (Some(a), Some(b)) if a.depth == b.depth && a.ordinal != b.ordinal => {
                (left, right) = (a.ordinal, b.ordinal);
            }
            _ => {
                let a = parent(state, one)?;
                let b = parent(state, other)?;
                if a.depth != b.depth {
                    return None;
                }
                (left, right) = (a.ordinal, b.ordinal);
            }
        }
        steps += 2;
    }
    let base = entry(state, left)?;
    let contains_merge = [left_index, right_index]
        .iter()
        .filter_map(|index| index.last_merge)
        .any(|merge| merge.depth > base.mainline.depth);
    if contains_merge {
        return None;
    }
    Some((left, steps))
}

pub(super) fn position(
    state: &CompositeHistoryCatalogState,
    target: u64,
    source: u64,
) -> Option<(bool, usize)> {
    if !state.retiring.is_empty() {
        return None;
    }
    let target_depth = entry(state, target)?.mainline.depth;
    let source_depth = entry(state, source)?.mainline.depth;
    if target_depth > source_depth {
        return Some((false, 0));
    }
    let (selected, steps) = at_depth(state, source, target_depth)?;
    Some((selected == target, steps))
}

impl CompositeHistoryCatalog {
    pub(crate) fn mainline_position(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        head: &CompositeCommitIdentity,
        distance: u64,
    ) -> Result<std::sync::Arc<CompositeRuntimeWorldCommit>, Denial> {
        let state = self.admit_walk(execution, head, head)?;
        if !state.retiring.is_empty() {
            return Err(Denial::HistoryUnavailable);
        }
        let start = entry(&state, head.ordinal()).ok_or(Denial::HistoryUnavailable)?;
        let depth = start
            .mainline
            .depth
            .checked_sub(distance)
            .ok_or(Denial::HistoryUnavailable)?;
        let (node, visited) =
            at_depth(&state, head.ordinal(), depth).ok_or(Denial::HistoryUnavailable)?;
        super::graph_walk::charge(execution, visited)?;
        Ok(entry(&state, node)
            .ok_or(Denial::HistoryUnavailable)?
            .shared_commit())
    }
}

fn at_depth(state: &CompositeHistoryCatalogState, start: u64, depth: u64) -> Option<(u64, usize)> {
    let mut current = start;
    let mut steps = 0;
    loop {
        let entry = entry(state, current)?;
        if entry.mainline.depth == depth {
            return Some((current, steps));
        }
        let next = entry
            .mainline
            .jump
            .filter(|jump| jump.depth >= depth)
            .or_else(|| parent(state, entry))?;
        if next.depth < depth {
            return None;
        }
        current = next.ordinal;
        steps += 1;
    }
}

fn parent(
    state: &CompositeHistoryCatalogState,
    entry: &CompositeHistoryCatalogEntry,
) -> Option<MainlinePoint> {
    let (parent, _) = effective_parent(state, entry.commit())?;
    let depth = self::entry(state, parent.ordinal())?.mainline.depth;
    Some(MainlinePoint {
        ordinal: parent.ordinal(),
        depth,
    })
}

impl CompositeHistoryCatalog {
    pub(crate) fn bind_checkpoint_index(
        &self,
        index: worth_execution::ExecutionOrderedMap<u64, CheckpointMainlineEntry>,
    ) {
        let mut state = super::lock_state(&self.state);
        assert!(state.entries.is_empty());
        assert!(state.checkpoint_index.replace(index).is_none());
    }

    pub(crate) fn clear_checkpoint_index(&self) {
        super::lock_state(&self.state).checkpoint_index.take();
    }
}
