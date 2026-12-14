//! Dirty-only dependency planning. The branch index owns one entry per
//! authored root. Its batch query intersects just the selected postings,
//! even if every clean item in the branch covers the same point.
mod honesty;
mod overlap;
use super::{BTreeMap, DerivedState, Error, NodeId, RowSpace, Schema, Work};
use crate::indexes::{field, rank_of};
use crate::rows::{source_record, EmissionSource};
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_id::EntityId;
use worth_ptree::{Count, HeapNodeStore, PTree};
use worth_value::{Footprint, RankedFootprint};

#[derive(Clone)]
pub(crate) struct FootprintIndex(PTree<EntityId, Arc<RankedFootprint>, Count>);

impl Default for FootprintIndex {
    fn default() -> Self {
        Self(PTree::new(HeapNodeStore::new()))
    }
}

pub(crate) type Item = (u64, EntityId);

impl DerivedState {
    pub(crate) fn item(
        &self,
        schema: &Schema,
        rows: &RowSpace,
        node: NodeId,
    ) -> Result<Item, Error> {
        let (_, id) = self
            .target_of(node)
            .ok_or(Error::Corrupt("missing ranked subject"))?;
        if schema.emitted(id.table()) {
            let cell = rows
                .get(&source_record(id))?
                .ok_or(Error::Corrupt("missing source"))?;
            let rank = EmissionSource::decode(cell.cell())?
                .rank
                .ok_or(Error::Corrupt("missing root rank"))?;
            Ok((rank.rank, rank.root))
        } else {
            Ok((rank_of(schema, rows, id)?, id))
        }
    }
}

impl FootprintIndex {
    pub(crate) fn remove(&mut self, id: EntityId) {
        if !self.0.is_empty() {
            let Ok(next) = self.0.remove(&id);
            self.0 = next;
        }
    }

    pub(crate) fn plan(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        roots: &BTreeMap<Item, u64>,
        projected: &mut BTreeSet<Item>,
        work: &Work,
    ) -> Result<Dag, Error> {
        let dirty: Vec<_> = roots
            .keys()
            .copied()
            .filter(|item| projected.insert(*item))
            .collect();
        let updates = work.map_ordered(&dirty, |piece, &(_, id)| {
            piece.checkpoint()?;
            let Some(binding) = schema.footprint(id.table()) else {
                // An opaque root sharing this frontier is a serial barrier.
                return Ok::<_, Error>(Footprint::All.into());
            };
            let input = field(rows, id, binding.0)?;
            (binding.1)(input.as_deref().unwrap_or_default())
        })?;
        for (&(_, id), value) in dirty.iter().zip(updates) {
            let Ok(next) = self.0.insert(id, Arc::new(value));
            self.0 = next;
        }
        let mut partitions = BTreeMap::<_, Vec<_>>::new();
        let mut dag = Dag::default();
        for (&item, &cluster) in roots {
            let slot = dag.nodes.len();
            dag.nodes.push(Vertex {
                item,
                degree: 0,
                outgoing: Vec::new(),
            });
            dag.slots.insert(item, slot);
            let Ok(posting) = self.0.get(&item.1);
            partitions.entry(cluster).or_default().push((
                slot,
                item.1,
                posting.ok_or(Error::Corrupt("missing footprint"))?.clone(),
            ));
        }
        for partition in partitions.values() {
            overlap::connect(partition, &mut dag)?;
        }
        dag.initialize()?;
        Ok(dag)
    }
}

struct Vertex {
    item: Item,
    degree: usize,
    outgoing: Vec<usize>,
}

#[derive(Default)]
pub(crate) struct Dag {
    // Dense slots follow canonical precedence. Only the two frontier
    // operations need tree lookups. An overlap costs O(1) per hit.
    nodes: Vec<Vertex>,
    slots: BTreeMap<Item, usize>,
    ready: BTreeSet<Item>,
}

impl Dag {
    fn edge(&mut self, a: usize, b: usize) -> Result<(), Error> {
        let later = self
            .nodes
            .get(b)
            .ok_or(Error::Corrupt("missing reader"))?
            .item;
        let earlier = self
            .nodes
            .get_mut(a)
            .ok_or(Error::Corrupt("missing writer"))?;
        if earlier.item.0 < later.0 {
            earlier.outgoing.push(b);
        }
        Ok(())
    }

    fn initialize(&mut self) -> Result<(), Error> {
        // A reference may also share several keys with the same writer.
        let mut seen = vec![None; self.nodes.len()];
        for (slot, node) in self.nodes.iter_mut().enumerate() {
            node.outgoing.retain(|&to| {
                seen.get_mut(to)
                    .is_some_and(|last| last.replace(slot) != Some(slot))
            });
        }
        for slot in 0..self.nodes.len() {
            let (prefix, rest) = self.nodes.split_at_mut(slot + 1);
            let node = prefix.last().ok_or(Error::Corrupt("missing vertex"))?;
            if node.degree == 0 {
                self.ready.insert(node.item);
            }
            for &to in &node.outgoing {
                let next = rest
                    .get_mut(to - slot - 1)
                    .ok_or(Error::Corrupt("missing edge"))?;
                next.degree += 1;
            }
        }
        Ok(())
    }

    pub(crate) fn take_wave(&mut self) -> BTreeSet<Item> {
        std::mem::take(&mut self.ready)
    }

    pub(crate) fn release(&mut self, item: Item) -> Result<(), Error> {
        let vertex = self
            .slots
            .remove(&item)
            .and_then(|i| self.nodes.get_mut(i))
            .ok_or(Error::Corrupt("missing released root"))?;
        for reader in std::mem::take(&mut vertex.outgoing) {
            let next = self
                .nodes
                .get_mut(reader)
                .ok_or(Error::Corrupt("missing dependent"))?;
            next.degree = next
                .degree
                .checked_sub(1)
                .ok_or(Error::Corrupt("duplicate release"))?;
            if next.degree == 0 {
                self.ready.insert(next.item);
            }
        }
        Ok(())
    }
}
