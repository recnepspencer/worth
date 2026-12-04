//! Ancestry reachability over first-parent runs joined by recorded merge edges.

use worth_execution::{ExecutionOrderedMap, ExecutionOrderedMapDenial, ExecutionRequest};

use super::graph_walk;
use super::mainline::{entry, position};
use super::support::effective_parent;
use super::{
    CompositeHistoryCatalogDenial, CompositeHistoryCatalogState, CompositeMergeBaseDenial as Denial,
};

/// Decide retained ancestry while visiting only runs that may contain the
/// source and merge edges that could reach it. Each run seeks its source depth
/// once. An interrupted retirement or a missing skip coordinate leaves the
/// retained graph walker to decide the exact meaning of the gap.
pub(super) fn contains(
    execution: &ExecutionRequest<'_, '_>,
    state: &CompositeHistoryCatalogState,
    source: u64,
    head: u64,
    maximum: usize,
) -> Result<Option<(bool, usize)>, Denial> {
    if !state.retiring.is_empty() {
        return Ok(None);
    }
    let Some(source_entry) = entry(state, source) else {
        return Ok(None);
    };
    let mut walk = MergeRuns {
        frontier: ExecutionOrderedMap::default(),
        source,
        generation: source_entry.commit().generation(),
        visited: 0,
        maximum,
    };
    // The first run needs no worklist storage.
    let mut current = Some(head);
    while let Some(head) = current {
        if head >= source {
            let Some((found, steps)) = position(state, source, head) else {
                return Ok(None);
            };
            walk.visit(execution, steps)?;
            if found {
                return Ok(Some((true, walk.visited)));
            }
            if let Some(split) = entry(state, head).and_then(|entry| entry.mainline.last_merge) {
                let Some(merge) = entry(state, split.ordinal) else {
                    return Ok(None);
                };
                let merge = merge.commit();
                if merge.generation() > walk.generation {
                    let Some(alternate) = merge.parent().merged_source() else {
                        return Ok(None);
                    };
                    let Some((parent, _)) = effective_parent(state, merge) else {
                        return Ok(None);
                    };
                    walk.schedule(execution, alternate.ordinal())?;
                    walk.schedule(execution, parent.ordinal())?;
                }
            }
        }
        current = walk.next(execution)?;
    }
    Ok(Some((false, walk.visited)))
}

struct MergeRuns {
    frontier: ExecutionOrderedMap<u64, ()>,
    source: u64,
    generation: u64,
    visited: usize,
    maximum: usize,
}

impl MergeRuns {
    fn visit(&mut self, execution: &ExecutionRequest<'_, '_>, steps: usize) -> Result<(), Denial> {
        let steps = steps.saturating_add(1);
        self.visited = self.visited.saturating_add(steps);
        if self.visited > self.maximum {
            return Err(Denial::WalkBudgetExhausted);
        }
        graph_walk::charge(execution, steps)
    }

    fn schedule(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        parent: u64,
    ) -> Result<(), Denial> {
        if parent >= self.source && !self.frontier.contains_key(&parent) {
            self.frontier
                .insert_cloned_native_for_request(&parent, &(), *execution)
                .map_err(funding_denial)?;
        }
        Ok(())
    }

    fn next(&mut self, execution: &ExecutionRequest<'_, '_>) -> Result<Option<u64>, Denial> {
        // Ordinals strictly decrease on parent edges. Taking the newest pending
        // node first prevents a duplicate path from reintroducing a read node.
        let Some(index) = self.frontier.len().checked_sub(1) else {
            return Ok(None);
        };
        let ordinal = *self
            .frontier
            .entry_at(index)
            .expect("last frontier entry")
            .0;
        self.frontier
            .remove_for_request(&ordinal, *execution)
            .map_err(funding_denial)?;
        Ok(Some(ordinal))
    }
}

fn funding_denial(cause: ExecutionOrderedMapDenial) -> Denial {
    match cause {
        ExecutionOrderedMapDenial::Request(cause) => {
            CompositeHistoryCatalogDenial::InspectionRequest(cause).into()
        }
        ExecutionOrderedMapDenial::Allocation(_) => {
            CompositeHistoryCatalogDenial::InspectionBackingUnavailable.into()
        }
        ExecutionOrderedMapDenial::CapacityOverflow => {
            CompositeHistoryCatalogDenial::ArithmeticOverflow.into()
        }
    }
}
