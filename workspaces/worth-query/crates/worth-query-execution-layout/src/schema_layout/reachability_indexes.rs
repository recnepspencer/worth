//! Bind declared recursive relations to Relational's maintained reachability
//! closures, and compile each authorization step against the schema.
//!
//! A compiled step is fixed once, at installation, by the declaration's
//! planning rule (`ApplicationAuthorizationStepPlan::compile`), with each
//! declared closure bound to its installed index.
use super::{WorthQueryPrimaryGraphLayout, WorthQueryPrimaryRelationLayout};
use std::collections::BTreeMap;
use worth_relational::facade::authorization::{
    RelationalAuthorizationTraversalDirection as Direction,
    RelationalAuthorizationTraversalMode as Mode, RelationalAuthorizationTraversalSide as Side,
};
use worth_relational::facade::identity::KindId;
use worth_relational::facade::indexes::{DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind};

/// Relation kind to its installed closure.
pub(super) type ReachabilityIndexes = BTreeMap<KindId, DerivedIndexId>;

/// One compiled authorization step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryCompiledStepPlan {
    /// Answered by the relation's maintained closure.
    Indexed(DerivedIndexId),
    /// Read live from a fixed end, or from the cheaper end per check.
    Live(Side),
}

impl WorthQueryPrimaryGraphLayout {
    pub fn register_reachability_indexes<E>(
        &mut self,
        mut register: impl FnMut(DerivedIndexDefinition) -> Result<Option<DerivedIndexId>, E>,
    ) -> Result<(), E> {
        let mut indexes = ReachabilityIndexes::new();
        for relation in self.relation_kinds.values() {
            let Some(closure) = &relation.recursive else {
                continue;
            };
            let index = register(DerivedIndexDefinition {
                index_id: DerivedIndexId(0),
                name: format!("application-closure.{}", closure.index),
                kind: DerivedIndexKind::RelationReachability {
                    relation_kind: relation.kind,
                    entity_kind: relation.from,
                    max_depth: closure.max_depth,
                    max_pairs: closure.max_pairs,
                },
                branch_scoped: true,
                unique_entity_kind: None,
            })?;
            if let Some(index) = index {
                indexes.insert(relation.kind, index);
            }
        }
        self.reachability = indexes;
        Ok(())
    }

    pub fn reachability_index(&self, relation: KindId) -> Option<DerivedIndexId> {
        self.reachability.get(&relation).copied()
    }

    /// Each installed closure: its relation, its declared index name and its
    /// installed index, in relation order.
    pub fn reachability_closures(&self) -> impl Iterator<Item = (&str, &str, DerivedIndexId)> + '_ {
        self.relation_kinds.iter().filter_map(|(name, relation)| {
            let closure = relation.recursive.as_ref()?;
            let index = self.reachability.get(&relation.kind)?;
            Some((name.as_str(), closure.index.as_str(), *index))
        })
    }

    pub fn reachability_index_ids(&self) -> impl Iterator<Item = DerivedIndexId> + '_ {
        self.reachability.values().copied()
    }

    /// Compile one step over `relation` in `direction` and `mode` with the
    /// declaration's planning rule, binding a closure to its installed index.
    pub fn compile_step(
        &self,
        relation: &WorthQueryPrimaryRelationLayout,
        direction: Direction,
        mode: Mode,
    ) -> WorthQueryCompiledStepPlan {
        use worth_query_installation::facade::{
            ApplicationAuthorizationReadSide as Read, ApplicationAuthorizationStepPlan as Plan,
            ApplicationAuthorizationTraversalDirection as Authored,
            ApplicationAuthorizationTraversalMode as AuthoredMode,
        };
        let authored_direction = match direction {
            Direction::Forward => Authored::Forward,
            Direction::Reverse => Authored::Reverse,
        };
        // Depth does not enter the plan; only the transitive shape does.
        let authored_mode = match mode {
            Mode::Transitive { include_self, .. } => AuthoredMode::Transitive {
                include_self,
                max_depth:
                    worth_query_installation::facade::ApplicationAuthorizationTransitiveDepth::new(
                        1,
                    )
                    .expect("one hop is a valid depth"),
            },
            Mode::Single => AuthoredMode::Single,
            Mode::All => AuthoredMode::All,
        };
        let cardinality = worth_foundational::RelationCardinality::new(
            None,
            relation.source_max,
            None,
            relation.target_max,
            None,
            None,
        );
        let closure = relation
            .recursive
            .as_ref()
            .map(|closure| closure.index.as_str());
        match Plan::compile(closure, cardinality, authored_direction, authored_mode) {
            Plan::Closure { .. } => match self.reachability_index(relation.kind) {
                Some(index) => WorthQueryCompiledStepPlan::Indexed(index),
                // A closure not yet installed reads live, reaching the same set.
                None => WorthQueryCompiledStepPlan::Live(Side::Probe),
            },
            Plan::Live(Read::Probe) => WorthQueryCompiledStepPlan::Live(Side::Probe),
            Plan::Live(Read::Forward) => WorthQueryCompiledStepPlan::Live(Side::Forward),
            Plan::Live(Read::Backward) => WorthQueryCompiledStepPlan::Live(Side::Backward),
        }
    }
}
