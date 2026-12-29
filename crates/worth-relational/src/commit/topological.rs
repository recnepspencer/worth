//! A rank is a stable scheduling hint until the owner's precedence graph
//! contradicts it. Only graph changes and writes to ranked rows open scopes.
//! All graph reads use the draft's fenced point and relation ranges.

use super::Tx;
use crate::lifecycle::EdgeLaw;
use crate::rows::{directory_key, locate, sources, targets, Draft, Edge};
use crate::schema::{Schema, TopologicalRank};
use crate::Error;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use worth_id::{usize_to_u64, EntityId, TableId};
use worth_value::Value;

pub(super) fn settle_topological_ranks(tx: &mut Tx) -> Result<(), Error> {
    if tx.schema.topological_ranks().is_empty()
        || tx.transition.laws().identified_edges == EdgeLaw::Exempt
    {
        return Ok(());
    }
    let schema = tx.schema.clone();
    for (table, owner) in touched(&schema, &mut tx.rows)? {
        let rule = schema
            .topological_ranks()
            .get(&table)
            .ok_or(Error::UnknownTable(table))?;
        let graph = Graph::load(&mut tx.rows, rule, owner)?;
        // Reuse sparse positions so only displaced members move. Missing
        // or duplicate positions require a fresh, dense sequence.
        let slots: BTreeSet<_> = graph.ranks.values().flatten().copied().collect();
        let complete = slots.len() == graph.ranks.len();
        if complete && graph.ordered() {
            continue;
        }
        let mut slots = slots.into_iter();
        for (position, id) in graph.order(owner)?.into_iter().enumerate() {
            let rank = if complete {
                slots
                    .next()
                    .ok_or(Error::Corrupt("missing rank position"))?
            } else {
                usize_to_u64(position)
            };
            if graph.ranks.get(&id) != Some(&Some(rank)) {
                tx.put(id, rule.field, vec![Value::UInt(rank)])?;
            }
        }
    }
    Ok(())
}

fn touched(schema: &Schema, rows: &mut Draft) -> Result<BTreeSet<(TableId, EntityId)>, Error> {
    let mut members = BTreeSet::new();
    let mut scopes = BTreeSet::new();
    let rules = schema.topological_ranks();
    for change in rows.changes()?.iter() {
        let key = change.key;
        let id = key.entity();
        let Some(rule) = rules.get(&id.table()) else {
            continue;
        };
        if key.bundled() || key == directory_key(id) {
            members.insert(id);
        } else if let Some(edge) = Edge::from_out_row(&key) {
            if edge.kind == rule.owner {
                // Includes a departing owner even after unlink or deletion.
                scopes.insert((id.table(), edge.to));
                members.insert(id);
            } else if rule.edges.contains(&edge.kind) {
                members.extend([id, edge.to]);
            }
        }
    }
    for id in members {
        let Some(rule) = rules.get(&id.table()) else {
            continue;
        };
        let owners = targets(rows, id, rule.owner)?;
        if owners.len() > 1 {
            return Err(Error::Law {
                entity: id,
                law: worth_value::GraphBreach::Cardinality,
            });
        }
        scopes.extend(owners.into_iter().map(|owner| (id.table(), owner)));
    }
    Ok(scopes)
}

struct Graph {
    ranks: BTreeMap<EntityId, Option<u64>>,
    outgoing: BTreeMap<EntityId, Vec<EntityId>>,
}

impl Graph {
    fn load(rows: &mut Draft, rule: &TopologicalRank, owner: EntityId) -> Result<Self, Error> {
        let placement = locate(rows, owner)?;
        let mut ranks = BTreeMap::new();
        for id in sources(rows, owner, rule.owner)? {
            let Some(at) = locate(rows, id)? else {
                continue;
            };
            // An explicit membership edge may not mix disclosure owners.
            if Some(at) != placement {
                return Err(Error::Law {
                    entity: id,
                    law: worth_value::GraphBreach::SamePartition,
                });
            }
            let key = crate::rows::aspect_key(at, id, rule.field);
            let rank = match rows.get(&key)?.as_ref().and_then(|c| c.inline()) {
                Some([Value::UInt(rank)]) => Some(*rank),
                _ => None,
            };
            ranks.insert(id, rank);
        }
        let mut outgoing = BTreeMap::<_, Vec<_>>::new();
        for &from in ranks.keys() {
            for &kind in &rule.edges {
                for to in targets(rows, from, kind)? {
                    if ranks.contains_key(&to) {
                        outgoing.entry(from).or_default().push(to);
                    }
                }
            }
        }
        Ok(Self { ranks, outgoing })
    }

    // A strict increase on every edge already rules out cycles.
    fn ordered(&self) -> bool {
        self.outgoing.iter().all(|(from, later)| {
            later
                .iter()
                .all(|to| self.ranks.get(from) < self.ranks.get(to))
        })
    }

    fn order(&self, owner: EntityId) -> Result<Vec<EntityId>, Error> {
        let mut incoming = BTreeMap::<_, usize>::new();
        for &to in self.outgoing.values().flatten() {
            *incoming.entry(to).or_default() += 1;
        }
        let priority = |id| {
            Reverse((
                self.ranks.get(&id).copied().flatten().unwrap_or(u64::MAX),
                id,
            ))
        };
        let mut ready: BinaryHeap<_> = self
            .ranks
            .keys()
            .copied()
            .filter(|id| !incoming.contains_key(id))
            .map(priority)
            .collect();
        let mut order = Vec::with_capacity(self.ranks.len());
        while let Some(Reverse((_, id))) = ready.pop() {
            order.push(id);
            for &to in self.outgoing.get(&id).into_iter().flatten() {
                let count = incoming
                    .get_mut(&to)
                    .ok_or(Error::Corrupt("missing rank indegree"))?;
                *count -= 1;
                if *count == 0 {
                    ready.push(priority(to));
                }
            }
        }
        if order.len() != self.ranks.len() {
            return Err(Error::TopologicalRankCycle { owner });
        }
        Ok(order)
    }
}
