use std::collections::BTreeSet;

use worth_foundational::facade::AspectFieldLocator;

use worth_relational_contracts::internal_port::identity::data::record_ids::{EntityId, RelationId};

use super::evidence::RelationalAuthorizationPathDependencies;
use super::reachability_index::RelationalAuthorizationReachabilityDependency;
use super::RelationalAuthorizationAdjacencyDependency;

pub(super) struct RelationalAuthorizationDependencySets {
    pub(super) entities: BTreeSet<EntityId>,
    pub(super) relations: BTreeSet<RelationId>,
    pub(super) adjacencies: BTreeSet<RelationalAuthorizationAdjacencyDependency>,
    pub(super) fields: BTreeSet<(EntityId, AspectFieldLocator)>,
    pub(super) reachability: BTreeSet<RelationalAuthorizationReachabilityDependency>,
}

impl RelationalAuthorizationDependencySets {
    pub(super) fn new(principal: EntityId) -> Self {
        Self {
            entities: BTreeSet::from([principal]),
            relations: BTreeSet::new(),
            adjacencies: BTreeSet::new(),
            fields: BTreeSet::new(),
            reachability: BTreeSet::new(),
        }
    }

    /// A collection with no dependency yet, for a read that may be discarded.
    pub(super) fn empty() -> Self {
        Self {
            entities: BTreeSet::new(),
            relations: BTreeSet::new(),
            adjacencies: BTreeSet::new(),
            fields: BTreeSet::new(),
            reachability: BTreeSet::new(),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.entities.len()
            + self.relations.len()
            + self.adjacencies.len()
            + self.fields.len()
            + self.reachability.len()
    }

    /// Keep every dependency `other` collected as well.
    pub(super) fn absorb(&mut self, other: Self) {
        self.entities.extend(other.entities);
        self.relations.extend(other.relations);
        self.adjacencies.extend(other.adjacencies);
        self.fields.extend(other.fields);
        self.reachability.extend(other.reachability);
    }

    pub(super) fn finish(self) -> RelationalAuthorizationPathDependencies {
        RelationalAuthorizationPathDependencies {
            entities: self.entities.into_iter().collect(),
            relations: self.relations.into_iter().collect(),
            adjacency_lists: self.adjacencies.into_iter().collect(),
            fields: self.fields.into_iter().collect(),
            reachability: self.reachability.into_iter().collect(),
        }
    }
}
