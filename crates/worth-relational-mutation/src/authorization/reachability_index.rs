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

use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::EntityId;
use crate::contracts::indexes::data::definition::DerivedIndexId;
use worth_relational_branch::internal_port::indexes::data::relation_reachability::{
    ReachabilityDirection, RelationReachabilityIndex,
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
    selected: BTreeMap<DerivedIndexId, SelectedClosure>,
}

#[derive(Clone)]
struct SelectedClosure {
    relation_kind: KindId,
    entity_kind: KindId,
    generation: SharedDerivedIndexGeneration,
}

impl std::fmt::Debug for RelationalAuthorizationReachabilityIndexes {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.debug_set().entries(self.selected.keys()).finish()
    }
}

impl RelationalAuthorizationReachabilityIndexes {
    /// Keep one selected generation of a closure declared over
    /// `relation_kind` between `entity_kind` entities. A generation of any
    /// other kind is not a closure and is ignored.
    pub fn select(
        &mut self,
        index: DerivedIndexId,
        relation_kind: KindId,
        entity_kind: KindId,
        generation: SharedDerivedIndexGeneration,
    ) {
        if matches!(
            generation.entries,
            DerivedIndexEntries::RelationReachability(_)
        ) {
            self.selected.insert(
                index,
                SelectedClosure {
                    relation_kind,
                    entity_kind,
                    generation,
                },
            );
        }
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    /// The closure this traversal may read at the selected snapshot.
    pub(crate) fn for_traversal(
        &self,
        traversal: &RelationalAuthorizationTraversal,
    ) -> Option<(DerivedIndexId, &RelationReachabilityIndex)> {
        let index = traversal.reachability_index()?;
        let selected = self.selected.get(&index)?;
        let covers = selected.relation_kind == traversal.relation_kind()
            && selected.entity_kind == traversal.from_kind()
            && selected.entity_kind == traversal.to_kind();
        match &selected.generation.entries {
            DerivedIndexEntries::RelationReachability(closure) if covers => Some((index, closure)),
            _ => None,
        }
    }

    /// The closure selected for `index`, whatever traversal names it.
    pub(crate) fn closure(&self, index: DerivedIndexId) -> Option<&RelationReachabilityIndex> {
        match &self.selected.get(&index)?.generation.entries {
            DerivedIndexEntries::RelationReachability(closure) => Some(closure),
            _ => None,
        }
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
