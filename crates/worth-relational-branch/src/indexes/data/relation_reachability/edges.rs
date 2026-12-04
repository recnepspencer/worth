//! The closure graph's edges: live relations between live endpoints, with
//! both adjacency orders and the relation coordinates that produced them.
//!
//! Several relations may join the same ordered pair; the pair is one closure
//! edge while at least one of them remains.
use super::ClosureKey;
use crate::identity::data::{EntityId, RelationId};
use serde::{Deserialize, Serialize};

type Adjacency<K, V> = im::OrdMap<V, im::OrdMap<V, im::OrdSet<K>>>;

/// Keyed edges: each key `K` (a relation, or a product edge derived from
/// one) joins one ordered vertex pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReachabilityEdges<K: ClosureKey = RelationId, V: ClosureKey = EntityId> {
    outgoing: Adjacency<K, V>,
    incoming: Adjacency<K, V>,
    relations: im::OrdMap<K, (V, V)>,
}

impl<K: ClosureKey, V: ClosureKey> Default for ReachabilityEdges<K, V> {
    fn default() -> Self {
        Self {
            outgoing: im::OrdMap::new(),
            incoming: im::OrdMap::new(),
            relations: im::OrdMap::new(),
        }
    }
}

/// What one relation edit did to the closure edge set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EdgeTransition<V = EntityId> {
    /// The ordered pair gained its first relation.
    Inserted(V, V),
    /// The ordered pair lost its last relation.
    Deleted(V, V),
}

impl<K: ClosureKey, V: ClosureKey> ReachabilityEdges<K, V> {
    pub fn relation_count(&self) -> usize {
        self.relations.len()
    }

    pub fn coordinate(&self, relation: K) -> Option<(V, V)> {
        self.relations.get(&relation).copied()
    }

    pub fn contains(&self, source: V, target: V) -> bool {
        self.outgoing
            .get(&source)
            .is_some_and(|targets| targets.contains_key(&target))
    }

    /// Distinct closure-edge targets of `source`, in canonical order.
    pub fn successors(&self, source: V) -> impl Iterator<Item = V> + '_ {
        self.outgoing
            .get(&source)
            .into_iter()
            .flat_map(|targets| targets.keys().copied())
    }

    /// Distinct closure-edge sources into `target`, in canonical order.
    pub fn predecessors(&self, target: V) -> impl Iterator<Item = V> + '_ {
        self.incoming
            .get(&target)
            .into_iter()
            .flat_map(|sources| sources.keys().copied())
    }

    pub fn out_degree(&self, source: V) -> usize {
        self.outgoing.get(&source).map_or(0, im::OrdMap::len)
    }

    pub fn in_degree(&self, target: V) -> usize {
        self.incoming.get(&target).map_or(0, im::OrdMap::len)
    }

    /// Every relation incident to `entity`, in canonical order.
    pub fn incident_relations(&self, entity: V) -> Vec<K> {
        let mut relations: Vec<K> = [&self.outgoing, &self.incoming]
            .into_iter()
            .filter_map(|adjacency| adjacency.get(&entity))
            .flat_map(|rows| rows.values().flat_map(|set| set.iter().copied()))
            .collect();
        relations.sort_unstable();
        relations.dedup();
        relations
    }

    /// Every source entity, in canonical order.
    pub fn sources(&self) -> impl Iterator<Item = V> + '_ {
        self.outgoing.keys().copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = (K, (V, V))> + '_ {
        self.relations
            .iter()
            .map(|(relation, coordinate)| (*relation, *coordinate))
    }

    pub fn owned_bytes(&self) -> u64 {
        (self.relations.len() as u64).saturating_mul((std::mem::size_of::<(K, V, V)>() * 3) as u64)
    }

    /// Move one relation to `coordinate` (`None` removes it). Returns the
    /// closure-edge transitions it caused, removal first. Logarithmic in the
    /// maps; never scans an adjacency list.
    pub fn set(
        &mut self,
        relation: K,
        coordinate: Option<(V, V)>,
    ) -> [Option<EdgeTransition<V>>; 2] {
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
        let listed = |adjacency: &Adjacency<K, V>| {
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
fn attach<K: ClosureKey, V: ClosureKey>(
    adjacency: &mut Adjacency<K, V>,
    near: V,
    far: V,
    relation: K,
) -> bool {
    let rows = adjacency.entry(near).or_default();
    let created = !rows.contains_key(&far);
    rows.entry(far).or_default().insert(relation);
    created
}

/// Remove `relation` from `near -> far`; true when the pair emptied.
fn detach<K: ClosureKey, V: ClosureKey>(
    adjacency: &mut Adjacency<K, V>,
    near: V,
    far: V,
    relation: K,
) -> bool {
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
