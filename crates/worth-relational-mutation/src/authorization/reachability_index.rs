//! The maintained reachability closures one authorization read may consult,
//! selected by their owner at the read's exact snapshot.
//!
//! A traversal names its closure (`RelationalAuthorizationTraversal::
//! reachability_index`); the step reads the closure only when the selected
//! generation exists at the snapshot and its declaration covers the
//! traversal's relation and endpoint kind. Otherwise the step walks its
//! relation live. Both answer the same set: the closure holds every live
//! path, and a declared depth longer than any stored shortest path cannot
//! truncate it.
use std::collections::BTreeMap;

use crate::contracts::identity::data::record_ids::EntityId;
use crate::contracts::indexes::data::definition::{DerivedIndexId, DerivedIndexKind};
use crate::contracts::indexes::data::path_materialization::{
    MaterializedPathStep, MaterializedStepDirection, MaterializedStepMode,
};
use worth_relational_branch::internal_port::indexes::data::path_materialization::PathMaterializationIndex;
use worth_relational_branch::internal_port::indexes::data::relation_reachability::{
    ReachabilityDirection, ReachabilityOverBudget, RelationReachabilityIndex,
};
use worth_relational_branch::internal_port::indexes::data::{
    DerivedIndexEntries, SharedDerivedIndexGeneration,
};

use super::RelationalAuthorizationTraversal;

/// One read of a maintained reachability closure. A decision that read the
/// closure depends on these entries, not on the relations behind them: an
/// edge write that changes reachability changes the entries in the same
/// commit.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RelationalAuthorizationReachabilityDependency {
    /// Every entity on one side of `root`, with its distance.
    Range {
        index: DerivedIndexId,
        root: EntityId,
        direction: ReachabilityDirection,
    },
    /// Whether `to` is reachable from `from`, and how far.
    Pair {
        index: DerivedIndexId,
        from: EntityId,
        to: EntityId,
    },
}

#[derive(Clone, Default)]
pub struct RelationalAuthorizationReachabilityIndexes {
    selected: BTreeMap<DerivedIndexId, Selected>,
}

#[derive(Clone)]
struct Selected {
    kind: DerivedIndexKind,
    generation: SharedDerivedIndexGeneration,
}

/// One selected generation a dependency stamp re-reads: a relation closure
/// keyed by entities, or a path materialization read at its principal and
/// scope layers.
#[derive(Clone, Copy)]
pub(crate) enum SelectedReachability<'a> {
    Closure(&'a RelationReachabilityIndex),
    Path(&'a PathMaterializationIndex),
}

impl std::fmt::Debug for RelationalAuthorizationReachabilityIndexes {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.debug_set().entries(self.selected.keys()).finish()
    }
}

impl RelationalAuthorizationReachabilityIndexes {
    /// Keep one selected generation of a closure or path materialization
    /// declared as `kind`. A generation whose entries do not match its kind
    /// is ignored.
    pub fn select(
        &mut self,
        index: DerivedIndexId,
        kind: &DerivedIndexKind,
        generation: SharedDerivedIndexGeneration,
    ) {
        let matching = matches!(
            (kind, &generation.entries),
            (
                DerivedIndexKind::RelationReachability { .. },
                DerivedIndexEntries::RelationReachability(_)
            ) | (
                DerivedIndexKind::AuthorizationPathMaterialization(_),
                DerivedIndexEntries::AuthorizationPathMaterialization(_)
            )
        );
        if matching {
            self.selected.insert(
                index,
                Selected {
                    kind: kind.clone(),
                    generation,
                },
            );
        }
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    /// The closure this traversal may read at the selected snapshot, with
    /// its declared depth.
    pub(crate) fn for_traversal(
        &self,
        traversal: &RelationalAuthorizationTraversal,
    ) -> Option<(DerivedIndexId, &RelationReachabilityIndex)> {
        let index = traversal.reachability_index()?;
        let (closure, _) = self.covering_closure(index, traversal)?;
        Some((index, closure))
    }

    fn covering_closure(
        &self,
        index: DerivedIndexId,
        traversal: &RelationalAuthorizationTraversal,
    ) -> Option<(&RelationReachabilityIndex, u32)> {
        let selected = self.selected.get(&index)?;
        match (&selected.kind, &selected.generation.entries) {
            (
                DerivedIndexKind::RelationReachability {
                    relation_kind,
                    entity_kind,
                    max_depth,
                    ..
                },
                DerivedIndexEntries::RelationReachability(closure),
            ) if *relation_kind == traversal.relation_kind()
                && *entity_kind == traversal.from_kind()
                && *entity_kind == traversal.to_kind()
                && closure.over_budget().is_none() =>
            {
                Some((closure, *max_depth))
            }
            _ => None,
        }
    }

    /// The materialization this path may read at the selected snapshot: it
    /// is within its own pair ceiling, its declared steps are the path's
    /// steps, and every transitive step is answered by an exact selected
    /// closure whose declared depth is within the step's depth. An exact
    /// closure holds no shortest path past its declared depth (a deeper one
    /// puts it over budget), so the materialization's unbounded closures
    /// reach exactly the bounded steps' sets.
    pub(crate) fn for_path(
        &self,
        path: &super::RelationalAuthorizationPathPlan,
    ) -> Option<(DerivedIndexId, &PathMaterializationIndex)> {
        let index = path.materialization()?;
        let selected = self.selected.get(&index)?;
        let (
            DerivedIndexKind::AuthorizationPathMaterialization(definition),
            DerivedIndexEntries::AuthorizationPathMaterialization(materialized),
        ) = (&selected.kind, &selected.generation.entries)
        else {
            return None;
        };
        let covers = definition.steps.len() == path.traversals().len()
            && definition
                .steps
                .iter()
                .zip(path.traversals())
                .all(|(step, traversal)| self.step_covers(step, traversal));
        (covers && materialized.graph().over_budget().is_none()).then_some((index, materialized))
    }

    fn step_covers(
        &self,
        step: &MaterializedPathStep,
        traversal: &RelationalAuthorizationTraversal,
    ) -> bool {
        use super::{
            RelationalAuthorizationTraversalDirection as Direction,
            RelationalAuthorizationTraversalMode as Mode,
        };
        let direction = match traversal.direction() {
            Direction::Forward => MaterializedStepDirection::Forward,
            Direction::Reverse => MaterializedStepDirection::Reverse,
        };
        let (from, to) = match traversal.direction() {
            Direction::Forward => (traversal.from_kind(), traversal.to_kind()),
            Direction::Reverse => (traversal.to_kind(), traversal.from_kind()),
        };
        let mode = match traversal.mode() {
            Mode::Single => Some(MaterializedStepMode::Single),
            Mode::Transitive {
                include_self,
                max_depth,
            } => traversal
                .reachability_index()
                .and_then(|closure| self.covering_closure(closure, traversal))
                .filter(|(_, declared)| *declared <= max_depth)
                .map(|_| MaterializedStepMode::Closure { include_self }),
            Mode::All => None,
        };
        step.relation_kind == traversal.relation_kind()
            && step.direction == direction
            && step.from_kind == from
            && step.to_kind == to
            && mode == Some(step.mode)
    }

    /// The generation selected for `index`, whatever read names it. An
    /// over-budget closure or materialization answers nothing: a stamp
    /// against it is unavailable, never an empty match.
    pub(crate) fn reachability(&self, index: DerivedIndexId) -> Option<SelectedReachability<'_>> {
        match &self.selected.get(&index)?.generation.entries {
            DerivedIndexEntries::RelationReachability(closure)
                if closure.over_budget().is_none() =>
            {
                Some(SelectedReachability::Closure(closure))
            }
            DerivedIndexEntries::AuthorizationPathMaterialization(path)
                if path.graph().over_budget().is_none() =>
            {
                Some(SelectedReachability::Path(path))
            }
            _ => None,
        }
    }

    /// Each selected closure's or path materialization's pair count and
    /// over-budget mark, in index order.
    pub fn closure_states(&self) -> Vec<(DerivedIndexId, u64, Option<ReachabilityOverBudget>)> {
        self.selected
            .iter()
            .filter_map(|(index, selected)| match &selected.generation.entries {
                DerivedIndexEntries::RelationReachability(closure) => {
                    Some((*index, closure.pair_count(), closure.over_budget()))
                }
                DerivedIndexEntries::AuthorizationPathMaterialization(path) => {
                    Some((*index, path.pair_count(), path.graph().over_budget()))
                }
                _ => None,
            })
            .collect()
    }

    /// How many of `paths`' steps name a selected closure, and how many
    /// paths name a selected materialization, that are over budget at this
    /// snapshot: each walks live instead.
    pub(crate) fn fallbacks<'p>(
        &self,
        paths: impl IntoIterator<Item = &'p super::RelationalAuthorizationPathPlan>,
    ) -> usize {
        let over = |index: DerivedIndexId| {
            self.selected
                .get(&index)
                .is_some_and(|selected| match &selected.generation.entries {
                    DerivedIndexEntries::RelationReachability(closure) => {
                        closure.over_budget().is_some()
                    }
                    DerivedIndexEntries::AuthorizationPathMaterialization(path) => {
                        path.graph().over_budget().is_some()
                    }
                    _ => false,
                })
        };
        paths
            .into_iter()
            .map(|path| {
                path.traversals()
                    .iter()
                    .filter_map(|traversal| traversal.reachability_index())
                    .chain(path.materialization())
                    .filter(|index| over(*index))
                    .count()
            })
            .sum()
    }
}

/// Selects the maintained closures at an exact snapshot for a durable
/// dependency comparison. Implemented by the snapshot's owning runtime.
pub trait RelationalAuthorizationReachabilitySelection {
    fn select_reachability_indexes(
        &self,
        snapshot: &worth_relational_branch::internal_port::snapshots::data::SnapshotHandle,
        indexes: &[DerivedIndexId],
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        RelationalAuthorizationReachabilityIndexes,
        super::RelationalAuthorizationDependencyDenial,
    >;
}
