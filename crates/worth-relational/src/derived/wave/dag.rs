//! Dirty roots run once ready. Clean forward hits between dirty ranks
//! serve only as precedence constraints until publication wakes them.
mod index;
use crate::derived::wave::Visible;
use crate::rows::directory_key;
pub(crate) use index::{FootprintIndex, FootprintWire};
mod history;
mod honesty;
pub(crate) use honesty::Discoveries;
mod publishers;
use super::{BTreeMap, DerivedState, Error, NodeId, RowSpace, Schema, Work};
use crate::indexes::{field, rank_of};
use crate::schema::Binding;
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_id::EntityId;
use worth_value::{Footprint, RankedFootprint};
// Replanning a downstream projection must retain every image that
// might still be visible until its writer publishes the replacement.
pub(crate) struct Image {
    extents: Vec<Arc<RankedFootprint>>,
    current: bool,
}

impl Image {
    pub(crate) fn invalidate(&mut self) {
        self.current = false;
    }
}

type Images = BTreeMap<Item, Image>;
pub(crate) type Projections = BTreeMap<u16, Images>;
pub(crate) type Item = (u64, EntityId);

/// The one projection of a root's scheduling image at `stage`, checked
/// against the closed-coordinate contract before anything plans or posts
/// it. Only an explicitly global stage orders every rank.
pub(crate) fn project_root(
    schema: &Schema,
    rows: &RowSpace,
    id: EntityId,
    stage: u16,
) -> Result<Arc<RankedFootprint>, Error> {
    let posting = match schema.footprint(id.table(), stage) {
        Some(Binding::Projection(source, extract, _)) => {
            let input = field(rows, id, *source)?.map(|c| c.materialize(rows.pages()));
            extract(input.transpose()?.as_deref().unwrap_or_default())?
        }
        Some(Binding::GlobalBarrier(_)) => Footprint::All.into(),
        None => return Err(Error::Schema("unbound ranked footprint")),
    };
    posting.validate().map_err(Error::Schema)?;
    Ok(Arc::new(publishers::resolve(schema, rows, id, posting)?))
}

/// A posting across one change. Until publication retracts the prior
/// image, a probe can still hit it.
pub(crate) struct PostingDelta<T>(Option<T>, Option<T>);

impl<T: PartialEq> PostingDelta<T> {
    pub(crate) fn between(old: Option<T>, new: Option<T>) -> Self {
        Self(old, new)
    }

    /// The current image, then the prior one while it still differs.
    pub(crate) fn images(self) -> impl Iterator<Item = T> {
        let Self(old, new) = self;
        let old = old.filter(|old| new.as_ref() != Some(old));
        new.into_iter().chain(old)
    }

    /// Both images, prior first, and none when the posting did not move.
    pub(crate) fn moved(self) -> impl Iterator<Item = T> {
        let Self(old, new) = self;
        let moved = old != new;
        old.into_iter().chain(new).filter(move |_| moved)
    }
}

impl DerivedState {
    pub(crate) fn partition(&self, node: NodeId) -> Result<u64, Error> {
        self.output_of(node)
            .map(|key| key.cluster())
            .ok_or(Error::Corrupt("missing rank partition"))
    }

    pub(crate) fn preview_root(
        &self,
        schema: &Schema,
        rows: &RowSpace,
        node: NodeId,
        id: EntityId,
    ) -> Result<EntityId, Error> {
        if schema.emitted(id.table()) && schema.rank_field(id.table()).is_some() {
            Ok(self.item(schema, rows, node)?.1)
        } else {
            Ok(id)
        }
    }

    pub(crate) fn item(
        &self,
        schema: &Schema,
        rows: &RowSpace,
        node: NodeId,
    ) -> Result<Item, Error> {
        let super::super::Target(_, id, _) = self
            .target_of(node)
            .ok_or(Error::Corrupt("missing ranked subject"))?;
        if schema.inherits_rank(id.table()) {
            let (rank, root) = crate::indexes::position(schema, rows, id)?;
            Ok((rank, root.ok_or(Error::Corrupt("missing root rank"))?))
        } else {
            Ok((rank_of(schema, rows, id)?, id))
        }
    }
}

impl index::Layer {
    fn project(
        &mut self,
        (schema, stage): (&Schema, u16),
        rows: (&RowSpace, &RowSpace),
        roots: &BTreeMap<Item, u64>,
        projected: &mut Images,
        work: &Work,
    ) -> Result<usize, Error> {
        let dirty = roots
            .keys()
            .filter(|k| !projected.get(*k).is_some_and(|p| p.current))
            .copied()
            .collect::<Vec<_>>();
        let count = dirty.len();
        let updates = work.map_ordered(&dirty, |piece, &(_, id)| {
            piece.checkpoint()?;
            let new = project_root(schema, rows.1, id, stage)?;
            // Until publication retracts this root's prior emissions, a
            // probe can still hit them. Plan with both images, persist only
            // the new one, and keep the prior one across frontier replans.
            let old = match self.get(id)? {
                Some((_, _, prior)) => Some(prior),
                None if rows.0.get(&directory_key(id))?.is_some() => {
                    Some(project_root(schema, rows.0, id, stage)?)
                }
                None => None,
            };
            Ok::<_, Error>(
                PostingDelta::between(old, Some(new))
                    .images()
                    .collect::<Vec<_>>(),
            )
        })?;
        for (item, mut images) in dirty.into_iter().zip(updates) {
            let cluster = *roots
                .get(&item)
                .ok_or(Error::Corrupt("missing partition"))?;
            let new = images.first().ok_or(Error::Corrupt("missing posting"))?;
            self.put(item.1, (cluster, item.0, new.clone()))?;
            if let Some(prior) = projected.remove(&item) {
                for extent in prior.extents {
                    if !images.contains(&extent) {
                        images.push(extent);
                    }
                }
            }
            projected.insert(
                item,
                Image {
                    extents: images,
                    current: true,
                },
            );
        }
        Ok(count)
    }
}

impl FootprintIndex {
    // Without a fixed stage, compare each table's first authored image.
    // Tables may start at different stage numbers in the same partition.
    // Use the same paged lanes, clean bridges and retirement rules for both
    // the prerequisite prefix and the subsequent derived frontiers.
    pub(crate) fn plan(
        &mut self,
        (schema, stage, discovered): (&Schema, Option<u16>, &Discoveries),
        rows: (&RowSpace, &RowSpace),
        roots: &BTreeMap<Item, u64>,
        projected: &mut Projections,
        work: &Work,
        sees: &Visible<'_>,
    ) -> Result<(Dag, usize), Error> {
        let layer_of = |id: EntityId| stage.or_else(|| schema.prerequisite_stage(id.table()));
        let mut layers = BTreeMap::<_, BTreeMap<_, _>>::new();
        let mut partitions = BTreeMap::<u64, BTreeSet<Item>>::new();
        let mut limits = BTreeMap::new();
        for (&item, &cluster) in roots {
            limits.insert(cluster, item.0);
            let at = layer_of(item.1).ok_or(Error::Schema("unbound ranked footprint"))?;
            if sees(item.1)? {
                partitions.entry(cluster).or_default().insert(item);
                layers.entry(at).or_default().insert(item, cluster);
            }
        }
        let mut count = 0;
        for (&at, items) in &layers {
            count += self.layer(at).project(
                (schema, at),
                rows,
                items,
                projected.entry(at).or_default(),
                work,
            )?;
        }
        if stage.is_none() {
            // An intermediate root can be clean and its table absent
            // from both dirty endpoints, with a different starting stage.
            for at in schema.prerequisite_stages() {
                layers.entry(at).or_default();
            }
        }
        let mut dag = Dag::default();
        for (cluster, items) in partitions {
            let mut clean = layers
                .keys()
                .map(|&at| (at, self.layer(at).clone()))
                .collect::<BTreeMap<_, _>>();
            let mut pending = Vec::new();
            let limit = *limits
                .get(&cluster)
                .ok_or(Error::Corrupt("missing rank limit"))?;
            for &item in &items {
                let at = layer_of(item.1).ok_or(Error::Corrupt("missing footprint layer"))?;
                clean
                    .get_mut(&at)
                    .ok_or(Error::Corrupt("missing layer"))?
                    .remove(item.1)?;
                let projection = projected
                    .get(&at)
                    .and_then(|p| p.get(&item))
                    .filter(|p| p.current)
                    .ok_or(Error::Corrupt("missing projection"))?;
                for v in &projection.extents {
                    pending.push((item, v.clone()));
                }
            }
            let mut reached = BTreeMap::<Item, Vec<_>>::new();
            while let Some((item, v)) = pending.pop() {
                for (&at, layer) in &mut clean {
                    for (hit, value) in layer.take_successors(cluster, item, limit, &v)? {
                        if layer_of(hit.1) == Some(at) && sees(hit.1)? {
                            pending.push((hit, value))
                        }
                    }
                }
                reached.entry(item).or_default().push(v);
            }
            let mut partition = Vec::new();
            for (item, values) in reached {
                let slot = dag.nodes.len();
                dag.nodes.push(Vertex {
                    cluster,
                    item,
                    degree: 0,
                    outgoing: Vec::new(),
                });
                dag.slots.insert(item, slot);
                if !items.contains(&item) {
                    dag.clean.insert(item);
                }
                partition.push((slot, item, values));
            }
            worth_value::footprint_edges(&partition, |a, b| dag.edge(a, b))?;
        }
        for (writer, reader) in &discovered.edges {
            if let (Some(&a), Some(&b)) = (dag.slots.get(writer), dag.slots.get(reader)) {
                dag.edge(a, b)?;
            }
        }
        dag.initialize()?;
        Ok((dag, count))
    }
}

struct Vertex {
    cluster: u64,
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
    clean: BTreeSet<Item>,
    bridges: Vec<Item>,
    // The first slot of each partition that may still be blocked.
    firsts: BTreeMap<u64, usize>,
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
            self.firsts.entry(node.cluster).or_insert(slot);
            if node.degree == 0 {
                if self.clean.contains(&node.item) {
                    self.bridges.push(node.item)
                } else {
                    self.ready.insert(node.item);
                }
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

    /// The rank of the first blocked root in `cluster`, clean ones included
    /// once `take_wave` drained those that wait for nothing. Slots follow
    /// rank and never block again, so each is passed once in all.
    pub(crate) fn limit(&mut self, cluster: u64) -> Option<u64> {
        let slot = self.firsts.get_mut(&cluster)?;
        while let Some(vertex) = self.nodes.get(*slot)
            && vertex.cluster == cluster
        {
            if vertex.degree > 0 {
                return Some(vertex.item.0);
            }
            *slot += 1;
        }
        None
    }

    pub(crate) fn take_wave(&mut self) -> Result<BTreeSet<Item>, Error> {
        while let Some(item) = self.bridges.pop() {
            self.release(item)?;
        }
        Ok(std::mem::take(&mut self.ready))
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
                if self.clean.contains(&next.item) {
                    self.bridges.push(next.item)
                } else {
                    self.ready.insert(next.item);
                }
            }
        }
        Ok(())
    }
}
