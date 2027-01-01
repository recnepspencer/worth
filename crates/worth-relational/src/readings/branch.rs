//! Reverse edges stay installed after a crossing. Only a head refutation
//! or retirement removes them.
use super::*;
use crate::{derived::signal, schema::RowStore, RowKey, RowRegions, RowSpace, RowVersion};
use worth_signal::{
    Batch, CausalBudget, EvaluationMode, Graph, ImpactSeed, SettledNode, SettledParts, SettledRead,
    SettledShape, Signal, SourceId,
};

type ReadingGraph = Graph<RowKey, Held, RowVersion, RowStore, RowRegions>;
#[derive(Clone, Default, PartialEq)]
pub(super) struct Held(
    Arc<BTreeMap<RowKey, Vec<usize>>>,
    Arc<Vec<(usize, crate::regions::RowRegion)>>,
);
impl Held {
    pub(super) fn recording(reads: &RecordedReads) -> Self {
        let mut regions = Vec::new();
        for (i, read) in reads.reads().iter().enumerate() {
            if let RecordedRead::Group {
                aspect, owner, key, ..
            } = read
            {
                regions.push((
                    i,
                    crate::regions::RowRegion::whole(
                        crate::regions::Lane::Global(*aspect),
                        crate::regions::Extent::Reduction(*owner, key.clone()),
                    ),
                ));
            }
            if let RecordedRead::Area {
                aspect,
                partition,
                corners,
                projected,
                ..
            } = read
            {
                let mut region = crate::regions::RowRegion::whole(
                    crate::regions::Lane::Global(*aspect),
                    crate::regions::Extent::Box(*corners, partition.clone()),
                );
                region.projected = projected.clone();
                regions.push((i, region));
            }
        }
        Self(Arc::new(reads.routes()), Arc::new(regions))
    }

    /// History needs only membership. The live graph still keeps the
    /// individual read indices for targeted comparison.
    pub(super) fn include(&mut self, reads: &RecordedReads) {
        let other = Self::recording(reads);
        Arc::make_mut(&mut self.0).extend(Arc::unwrap_or_clone(other.0));
        Arc::make_mut(&mut self.1).extend(Arc::unwrap_or_clone(other.1));
    }

    /// Build the page images once, retaining separate crossing bits for
    /// the line's own observations and the answers it was given.
    pub(super) fn crossed(
        &self,
        below: &Self,
        schema: &crate::Schema,
        rows: (&RowSpace, &RowSpace),
        changes: &[RowChange],
    ) -> Result<(bool, bool), Error> {
        let keys = recorded::changed(changes, rows.1)?;
        let aspects: BTreeSet<_> = self
            .1
            .iter()
            .chain(below.1.iter())
            .map(|(_, r)| r.lane.aspect())
            .collect();
        let images = if aspects.is_empty() {
            Vec::new()
        } else {
            crate::indexes::reading_crossings(schema, rows, changes, aspects.into_iter())?
        };
        let hits = |held: &Held| {
            keys.iter().any(|k| held.0.contains_key(k))
                || images
                    .iter()
                    .any(|image| held.1.iter().any(|(_, region)| image.crosses(region)))
        };
        Ok((hits(self), hits(below)))
    }
}

pub(super) struct Branch {
    graph: ReadingGraph,
    owners: BTreeMap<NodeId, NodeId>,
    // Keyed by question, not lease: replacement cannot strand its parents.
    parents: BTreeMap<ReadingKey, BTreeMap<NodeId, Vec<usize>>>,
    // Consecutive evictions can share the walk up a chain. Every incoming
    // edge still crosses its parent, but forward that parent only once until
    // a new edge, confirmation, comparison token or head needs a fresh walk.
    propagated: BTreeSet<NodeId>,
    source: SourceId,
    pub areas: BTreeMap<worth_id::SchemaAspectId, usize>,
    pub used: u64,
    pub head: CommitId,
    pub position: u64,
    positions: BTreeMap<CommitId, u64>,
    history: VecDeque<(u64, CommitId)>,
    pub nodes: BTreeMap<NodeId, Node>,
    // Across fork boundaries posture and epoch can differ. Retain the
    // original node order among just this question's candidates.
    pub by_audience: BTreeMap<AudienceKey, BTreeSet<NodeId>>,
    pub variants: BTreeMap<ReadingKey, VecDeque<NodeId>>,
}
pub(super) struct Node {
    pub signal: NodeId,
    pub children: BTreeSet<ReadingKey>,
    pub suspect: bool,
    pub key: ReadingKey,
    pub generation: u64,
    pub basis: CommitId,
    pub tracked: Option<u64>,
    pub frontier: ReadsToCompare,
    pub spans: VecDeque<(u64, Option<u64>)>,
    pub revision: u64,
    pub live: Arc<AtomicBool>,
}
impl Node {
    pub fn confirmed(&mut self, position: u64, head: Option<CommitId>) {
        if let Some(head) = head {
            self.tracked = Some(position);
            self.basis = head;
            self.frontier = ReadsToCompare::Crossed(BTreeSet::new());
        }
        self.spans
            .push_back((position, head.is_none().then_some(position)));
        if self.spans.len() > 16 {
            self.spans.pop_front();
        }
        self.revision += 1;
    }
    fn cross(&mut self, position: u64, indices: &[usize]) {
        if self.tracked.is_none() {
            return;
        }
        for (_, end) in &mut self.spans {
            if end.is_none() {
                *end = Some(position.saturating_sub(1));
            }
        }
        if let ReadsToCompare::Crossed(set) = &mut self.frontier {
            for &index in indices {
                set.insert(index);
                if set.len() > 64 {
                    self.frontier = ReadsToCompare::All;
                    break;
                }
            }
        }
        self.revision += 1;
    }
}
impl Branch {
    pub(super) fn candidates(&self, key: &ReadingKey) -> impl Iterator<Item = &NodeId> {
        let unbound = key.across_placements();
        let extra = (unbound != *key).then_some(unbound);
        std::iter::once(*key)
            .chain(extra)
            .filter_map(|k| self.variants.get(&k))
            .flat_map(|ids| ids.iter().rev())
    }
    pub fn new(root: &DbRoot, branch: BranchId) -> Result<Self, Error> {
        let head = root.reference(branch)?.head();
        let mut graph = ReadingGraph::new();
        let source = graph
            .add_source(RowSpace::new(&root.pages).tree().clone())
            .map_err(signal)?;
        Ok(Self {
            source,
            graph,
            owners: BTreeMap::new(),
            parents: BTreeMap::new(),
            propagated: BTreeSet::new(),
            head,
            areas: BTreeMap::new(),
            used: 0,
            position: 0,
            positions: BTreeMap::from([(head, 0)]),
            history: VecDeque::from([(0, head)]),
            nodes: BTreeMap::new(),
            by_audience: BTreeMap::new(),
            variants: BTreeMap::new(),
        })
    }
    pub fn retains(&self, position: u64) -> bool {
        self.history
            .front()
            .is_some_and(|&(first, _)| position >= first)
    }
    pub fn position_of(&self, at: CommitId) -> Option<u64> {
        self.positions.get(&at).copied()
    }
    pub fn install(&mut self, reads: &RecordedReads) -> Result<NodeId, Error> {
        self.link(Held::recording(reads), true)
    }
    fn link(&mut self, held: Held, active: bool) -> Result<NodeId, Error> {
        let source = self.source;
        let tracked = held.clone();
        let compute = Signal::derive(
            move |input: &mut worth_signal::Reads<
                '_,
                RowKey,
                Held,
                RowVersion,
                RowStore,
                RowRegions,
            >| {
                for key in tracked.0.keys().filter(|_| active) {
                    input.row(source, key)?;
                }
                for (_, region) in tracked.1.iter().filter(|_| active) {
                    input.region(source, region.clone())?;
                }
                Ok(tracked.clone())
            },
        )
        .lazy();
        let node = self.graph.add(compute).map_err(signal)?;
        let revision = self.graph.revision();
        let mut reads: Vec<_> = held
            .0
            .keys()
            .filter(|_| active)
            .map(|&key| SettledRead::Row {
                source,
                key,
                seen: None,
            })
            .collect();
        for (_, region) in held.1.iter() {
            *self.areas.entry(region.lane.aspect()).or_default() += 1;
            if active {
                reads.push(SettledRead::Region {
                    source,
                    region: Arc::new(region.clone()),
                });
            }
        }
        let record = SettledNode {
            node,
            shape: SettledShape::Derived {
                mode: EvaluationMode::Fresh,
            },
            value: Some(held),
            changed: revision,
            observed: revision,
            reads,
        };
        self.graph
            .hydrate_settled_subset(SettledParts {
                revision,
                nodes: vec![record],
            })
            .map_err(signal)?;
        Ok(node)
    }
    pub fn subscribe(&mut self, id: NodeId, node: &mut Node, reads: &RecordedReads) {
        self.propagated.clear();
        for (index, read) in reads.reads().iter().enumerate() {
            let RecordedRead::Asked {
                recipe, question, ..
            } = read
            else {
                continue;
            };
            let child = ReadingKey {
                recipe: RecipeKey(recipe.question_key(question)),
                ..node.key
            };
            self.parents
                .entry(child.across_placements())
                .or_default()
                .entry(id)
                .or_default()
                .push(index);
            node.children.insert(child.across_placements());
            if !self.candidates(&child).any(|n| {
                self.nodes.get(n).is_some_and(|n| {
                    !n.suspect
                        && n.tracked.is_some()
                        && n.spans.iter().any(|(_, end)| end.is_none())
                })
            }) {
                node.suspect = true;
                node.cross(self.position, &[index]);
            }
        }
    }

    // Follow each incident reverse edge once, even in diamonds and across
    // old variants whose historical ask orders form a cycle together.
    fn propagate(&mut self, mut queue: Vec<ReadingKey>, marked: &mut BTreeSet<NodeId>) {
        while let Some(child) = queue.pop() {
            let Some(parents) = self.parents.get(&child.across_placements()) else {
                continue;
            };
            for (&id, indices) in parents {
                if let Some(parent) = self.nodes.get_mut(&id) {
                    parent.suspect = true;
                    parent.cross(self.position, indices);
                    if marked.insert(id) {
                        queue.push(parent.key);
                    }
                }
            }
        }
    }

    pub fn invalidate_walk_for(&mut self, id: NodeId) {
        // A later eviction must invalidate a token even if this node was
        // already suspect before the caller started comparing it.
        if self.propagated.contains(&id) {
            self.propagated.clear();
        }
    }

    pub fn remove(&mut self, id: NodeId) -> Result<(), Error> {
        let Some(node) = self.nodes.remove(&id) else {
            return Ok(());
        };
        node.live.store(false, Ordering::Release);
        let mut marked = std::mem::take(&mut self.propagated);
        self.propagate(vec![node.key], &mut marked);
        self.propagated = marked;
        for child in node.children {
            if let Some(parents) = self.parents.get_mut(&child) {
                parents.remove(&id);
                if parents.is_empty() {
                    self.parents.remove(&child);
                }
            }
        }
        let audience = node.key.audience_key();
        if let Some(ids) = self.by_audience.get_mut(&audience) {
            ids.remove(&id);
            if ids.is_empty() {
                self.by_audience.remove(&audience);
            }
        }
        if let Some(list) = self.variants.get_mut(&node.key) {
            list.retain(|other| *other != id);
            if list.is_empty() {
                self.variants.remove(&node.key);
            }
        }
        self.owners.remove(&node.signal);
        self.unlink(node.signal)
    }
    // A settled signal has immutable dependencies. Keep the lease identity
    // stable when a refutation detaches them or a head confirmation restores them.
    pub fn relink(&mut self, id: NodeId, active: bool) -> Result<(), Error> {
        let old = self.nodes.get(&id).ok_or(Error::Poisoned)?.signal;
        let held = self
            .graph
            .peek(old)
            .map_err(signal)?
            .ok_or(Error::Poisoned)?
            .clone();
        let signal = self.link(held, active)?;
        self.unlink(old)?;
        self.owners.remove(&old);
        self.owners.insert(signal, id);
        self.nodes.get_mut(&id).ok_or(Error::Poisoned)?.signal = signal;
        Ok(())
    }
    fn unlink(&mut self, id: NodeId) -> Result<(), Error> {
        let held = self
            .graph
            .peek(id)
            .map_err(signal)?
            .ok_or(Error::Poisoned)?;
        for (_, region) in held.1.iter() {
            let aspect = region.lane.aspect();
            let count = self.areas.get_mut(&aspect).ok_or(Error::Poisoned)?;
            *count -= 1;
            if *count == 0 {
                self.areas.remove(&aspect);
            }
        }
        let mut batch = Batch::new();
        batch.remove(id);
        self.graph
            .commit(
                self.graph
                    .revision()
                    .next_commit()
                    .map_err(|_| Error::Poisoned)?,
                batch,
            )
            .map_err(signal)?;
        Ok(())
    }
    pub fn advance(
        &mut self,
        head: CommitId,
        changes: &[RowChange],
        rows: &RowSpace,
        areas: Vec<crate::regions::RowCrossing>,
        max_positions: NonZeroUsize,
    ) -> Result<u64, Error> {
        self.propagated.clear();
        self.position += 1;
        self.head = head;
        self.history.push_back((self.position, head));
        self.positions.insert(head, self.position);
        if self.history.len() > max_positions.get()
            && let Some((pos, old)) = self.history.pop_front()
            && self.position_of(old) == Some(pos)
        {
            self.positions.remove(&old);
        }
        let mut marked = BTreeSet::new();
        for key in recorded::changed(changes, rows)? {
            let impact = self
                .graph
                .impact(
                    &[ImpactSeed::Row(self.source, key)],
                    CausalBudget {
                        max_depth: 1,
                        max_nodes: self.nodes.len(),
                    },
                )
                .map_err(signal)?;
            for (_, id) in impact.readers {
                let held = self
                    .graph
                    .peek(id)
                    .map_err(signal)?
                    .ok_or(Error::Poisoned)?;
                let indices = held.0.get(&key).ok_or(Error::Poisoned)?;
                let id = self.owners.get(&id).copied().unwrap_or(id);
                let node = self.nodes.get_mut(&id).ok_or(Error::Poisoned)?;
                if node.tracked.is_some() {
                    node.cross(self.position, indices);
                    marked.insert(id);
                }
            }
        }
        let mut crossed = Vec::new();
        for crossing in areas {
            self.graph
                .region_readers(self.source, &crossing, |id, ordinal| {
                    crossed.push((id, ordinal))
                })
                .map_err(signal)?;
            for (id, ordinal) in crossed.drain(..) {
                let held = self
                    .graph
                    .peek(id)
                    .map_err(signal)?
                    .ok_or(Error::Poisoned)?;
                // Both link and hydration record the distinct point keys first.
                let region = ordinal.checked_sub(held.0.len()).ok_or(Error::Poisoned)?;
                let &(index, _) = held.1.get(region).ok_or(Error::Poisoned)?;
                let id = self.owners.get(&id).copied().unwrap_or(id);
                let node = self.nodes.get_mut(&id).ok_or(Error::Poisoned)?;
                if node.tracked.is_some() {
                    node.cross(self.position, &[index]);
                    marked.insert(id);
                }
            }
        }
        if !self.parents.is_empty() {
            let queue = marked
                .iter()
                .filter_map(|id| self.nodes.get(id).map(|n| n.key))
                .collect();
            self.propagate(queue, &mut marked);
        }
        Ok(worth_id::usize_to_u64(marked.len()))
    }
}
impl Drop for Branch {
    fn drop(&mut self) {
        for node in self.nodes.values() {
            node.live.store(false, Ordering::Release);
        }
    }
}

mod preview;
