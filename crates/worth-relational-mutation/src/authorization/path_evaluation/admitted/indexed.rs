//! Answer a transitive step from a maintained reachability closure.
//!
//! A closure range holds every entity on one side of a root with its
//! shortest distance, over the same live relations and live endpoints the
//! walk follows. The step's set is the root itself when inclusive, plus every
//! entity no farther than the step's depth. A step that must saturate refuses
//! exactly when some entity lies farther: its walk would find an unseen
//! successor at the bound.
//!
//! The read is the decision's dependency: the range (or the single pair a
//! probe looked up), never the relations behind it.
use std::collections::BTreeSet;

use super::{admission, transitive::Bounds, Context, ObservationResult, State};
use crate::authorization::{
    RelationalAuthorizationBudgetedObservationStop as Stop,
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationObservationDenial,
    RelationalAuthorizationReachabilityDependency as Read, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection,
};
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::indexes::data::relation_reachability::{
    ReachabilityDirection, RelationReachabilityIndex,
};
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;
use worth_relational_contracts::internal_port::indexes::data::definition::DerivedIndexId;

/// One traversal's closure, with the side its forward sense reads.
#[derive(Clone, Copy)]
pub(super) struct IndexedStep<'c> {
    pub(super) index: DerivedIndexId,
    pub(super) closure: &'c RelationReachabilityIndex,
    forward: ReachabilityDirection,
}

impl<'c> IndexedStep<'c> {
    pub(super) fn select(
        context: &Context<'c, '_>,
        traversal: &RelationalAuthorizationTraversal,
    ) -> Option<Self> {
        let (index, closure) = context.closures.for_traversal(traversal)?;
        let forward = match traversal.direction() {
            RelationalAuthorizationTraversalDirection::Forward => {
                ReachabilityDirection::Descendants
            }
            RelationalAuthorizationTraversalDirection::Reverse => ReachabilityDirection::Ancestors,
        };
        Some(Self {
            index,
            closure,
            forward,
        })
    }

    /// The side a walk against the traversal's direction reads.
    pub(super) fn backward(self) -> ReachabilityDirection {
        match self.forward {
            ReachabilityDirection::Descendants => ReachabilityDirection::Ancestors,
            ReachabilityDirection::Ancestors => ReachabilityDirection::Descendants,
        }
    }

    pub(super) fn forward(self) -> ReachabilityDirection {
        self.forward
    }

    /// Entries a range read of `root` on `side` would visit.
    pub(super) fn range_len(self, root: EntityId, side: ReachabilityDirection) -> usize {
        self.closure.row(root, side).map_or(0, |row| row.len())
    }

    /// The step's set from `root`, reading `side`. Spends one budget unit per
    /// entry; `None` means the range is longer than the remaining budget and
    /// nothing was recorded.
    pub(super) fn range<A: RelationalAuthorizationObservationAdmission>(
        self,
        execution: &ExecutionRequest<'_, '_>,
        root: EntityId,
        side: ReachabilityDirection,
        bounds: Bounds,
        budget: &mut usize,
        state: &mut State<'_, A>,
    ) -> ObservationResult<Option<BTreeSet<EntityId>>, A> {
        crate::contracts::execution::request_custody::check_request(execution)
            .map_err(Stop::Execution)?;
        let length = self.range_len(root, side);
        if length > *budget {
            return Ok(None);
        }
        *budget -= length;
        admission::prepare(state.admission, length as u64 + 1, 0)?;
        state.counters.reachability_ranges_read += 1;
        state.counters.reachability_entries_read += length;
        state.reachability(Read::Range {
            index: self.index,
            root,
            direction: side,
        })?;
        let mut reached = BTreeSet::new();
        if bounds.include_self {
            admission::ordered_insert::<A, EntityId>(state.admission, 0, 1, 0)?;
            reached.insert(root);
        }
        for (&entity, &depth) in self.closure.row(root, side).into_iter().flatten() {
            // The root, when included, is already in the set: a cycle back to
            // it beyond the depth reaches nothing new, as in the live walk.
            if bounds.include_self && entity == root {
                continue;
            }
            if depth <= bounds.max_depth {
                admission::ordered_insert::<A, EntityId>(state.admission, reached.len(), 1, 0)?;
                reached.insert(entity);
            } else if bounds.require_complete {
                return Err(Stop::Native(
                    RelationalAuthorizationObservationDenial::TransitiveDepthExhausted {
                        maximum_depth: bounds.max_depth,
                    },
                ));
            }
        }
        Ok(Some(reached))
    }

    /// Whether the step reaches `to` from `from` in its forward sense.
    pub(super) fn probe<A: RelationalAuthorizationObservationAdmission>(
        self,
        execution: &ExecutionRequest<'_, '_>,
        from: EntityId,
        to: EntityId,
        bounds: Bounds,
        state: &mut State<'_, A>,
    ) -> ObservationResult<bool, A> {
        if bounds.include_self && from == to {
            return Ok(true);
        }
        crate::contracts::execution::request_custody::check_request(execution)
            .map_err(Stop::Execution)?;
        admission::prepare(state.admission, 1, 0)?;
        state.counters.reachability_pairs_probed += 1;
        // The stored pair is oriented source-to-target of the relation.
        let (source, target) = match self.forward {
            ReachabilityDirection::Descendants => (from, to),
            ReachabilityDirection::Ancestors => (to, from),
        };
        state.reachability(Read::Pair {
            index: self.index,
            from: source,
            to: target,
        })?;
        Ok(self
            .closure
            .distance(source, target)
            .is_some_and(|depth| depth <= bounds.max_depth))
    }
}
