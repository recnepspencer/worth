//! The closure graph's edges: live relations between live endpoints, with
//! both adjacency orders and the relation coordinates that produced them.
//!
//! Several relations may join the same ordered pair; the pair is one closure
//! edge while at least one of them remains.
use crate::identity::data::{EntityId, RelationId};
use serde::{Deserialize, Serialize};

type Adjacency = im::OrdMap<EntityId, im::OrdMap<EntityId, im::OrdSet<RelationId>>>;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReachabilityEdges {
    outgoing: Adjacency,
    incoming: Adjacency,
    relations: im::OrdMap<RelationId, (EntityId, EntityId)>,
}

/// What one relation edit did to the closure edge set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EdgeTransition {
    /// The ordered pair gained its first relation.
    Inserted(EntityId, EntityId),
    /// The ordered pair lost its last relation.
    Deleted(EntityId, EntityId),
}

impl ReachabilityEdges {
    pub fn relation_count(&self) -> usize {
        self.relations.len()
    }

    pub fn coordinate(&self, relation: RelationId) -> Option<(EntityId, EntityId)> {
        self.relations.get(&relation).copied()
    }

    pub fn contains(&self, source: EntityId, target: EntityId) -> bool {
        self.outgoing
            .get(&source)
            .is_some_and(|targets| targets.contains_key(&target))
    }

    /// Distinct closure-edge targets of `source`, in canonical order.
    pub fn successors(&self, source: EntityId) -> impl Iterator<Item = EntityId> + '_ {
        self.outgoing
            .get(&source)
            .into_iter()
            .flat_map(|targets| targets.keys().copied())
    }

    /// Distinct closure-edge sources into `target`, in canonical order.
    pub fn predecessors(&self, target: EntityId) -> impl Iterator<Item = EntityId> + '_ {
        self.incoming
            .get(&target)
            .into_iter()
            .flat_map(|sources| sources.keys().copied())
    }

    pub fn out_degree(&self, source: EntityId) -> usize {
        self.outgoing.get(&source).map_or(0, im::OrdMap::len)
    }

    pub fn in_degree(&self, target: EntityId) -> usize {
        self.incoming.get(&target).map_or(0, im::OrdMap::len)
    }

    /// Every relation incident to `entity`, in canonical order.
    pub fn incident_relations(&self, entity: EntityId) -> Vec<RelationId> {
        let mut relations: Vec<RelationId> = [&self.outgoing, &self.incoming]
            .into_iter()
            .filter_map(|adjacency| adjacency.get(&entity))
            .flat_map(|rows| rows.values().flat_map(|set| set.iter().copied()))
            .collect();
        relations.sort_unstable();
        relations.dedup();
        relations
    }

    /// Every source entity, in canonical order.
    pub fn sources(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.outgoing.keys().copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = (RelationId, (EntityId, EntityId))> + '_ {
        self.relations
            .iter()
            .map(|(relation, coordinate)| (*relation, *coordinate))
    }

    pub fn owned_bytes(&self) -> u64 {
        (self.relations.len() as u64)
            .saturating_mul((std::mem::size_of::<(RelationId, EntityId, EntityId)>() * 3) as u64)
    }

    /// Move one relation to `coordinate` (`None` removes it). Returns the
    /// closure-edge transitions it caused, removal first. Logarithmic in the
    /// maps; never scans an adjacency list.
    pub fn set(
        &mut self,
        relation: RelationId,
        coordinate: Option<(EntityId, EntityId)>,
    ) -> [Option<EdgeTransition>; 2] {
        let prior = self.coordinate(relation);
        if prior == coordinate {
            return [None, None];
        }
        let mut transitions = [None, None];
        if let Some((source, target)) = prior {
            self.relations.remove(&relation);
            let emptied = detach(&mut self.outgoing, source, target, relation);
            detach(&mut self.incoming, target, source, relation);
            if emptied {
                transitions[0] = Some(EdgeTransition::Deleted(source, target));
            }
        }
        if let Some((source, target)) = coordinate {
            self.relations.insert(relation, (source, target));
            let created = attach(&mut self.outgoing, source, target, relation);
            attach(&mut self.incoming, target, source, relation);
            if created {
                transitions[1] = Some(EdgeTransition::Inserted(source, target));
            }
        }
        transitions
    }

    /// Both adjacency orders agree with the relation coordinates.
    pub fn consistent(
        &self,
        _lane: &crate::storage::substrate::maintenance::ReconstructionLane<'_>,
    ) -> bool {
        let listed = |adjacency: &Adjacency| {
            adjacency
                .values()
                .flat_map(|rows| rows.values())
                .map(im::OrdSet::len)
                .sum::<usize>()
        };
        listed(&self.outgoing) == self.relations.len()
            && listed(&self.incoming) == self.relations.len()
            && self.relations.iter().all(|(relation, (source, target))| {
                [
                    (&self.outgoing, source, target),
                    (&self.incoming, target, source),
                ]
                .into_iter()
                .all(|(adjacency, near, far)| {
                    adjacency
                        .get(near)
                        .and_then(|rows| rows.get(far))
                        .is_some_and(|rows| rows.contains(relation))
                })
            })
    }
}

/// Add `relation` under `near -> far`; true when the pair was absent.
fn attach(adjacency: &mut Adjacency, near: EntityId, far: EntityId, relation: RelationId) -> bool {
    let rows = adjacency.entry(near).or_default();
    let created = !rows.contains_key(&far);
    rows.entry(far).or_default().insert(relation);
    created
}

/// Remove `relation` from `near -> far`; true when the pair emptied.
fn detach(adjacency: &mut Adjacency, near: EntityId, far: EntityId, relation: RelationId) -> bool {
    let Some(rows) = adjacency.get_mut(&near) else {
        return false;
    };
    let mut emptied = false;
    if let Some(relations) = rows.get_mut(&far) {
        relations.remove(&relation);
        if relations.is_empty() {
            rows.remove(&far);
            emptied = true;
        }
    }
    if rows.is_empty() {
        adjacency.remove(&near);
    }
    emptied
}
