//! Reverse edges stay installed after a crossing. Only a head refutation
//! or retirement removes them.
use super::*;
use crate::{derived::signal, schema::RowStore, RowKey, RowRegions, RowSpace, RowVersion};
use worth_signal::{
    Batch, CausalBudget, EvaluationMode, Graph, ImpactSeed, SettledNode, SettledParts, SettledRead,
    SettledShape, Signal, SourceId,
};

type ReadingGraph = Graph<RowKey, Held, RowVersion, RowStore, RowRegions>;
#[derive(Clone, PartialEq)]
struct Held(
    Arc<BTreeMap<RowKey, Vec<usize>>>,
    Arc<Vec<(usize, crate::regions::RowRegion)>>,
);
pub(super) struct Branch {
    graph: ReadingGraph,
    owners: BTreeMap<NodeId, NodeId>,
    source: SourceId,
    pub areas: BTreeMap<worth_id::SchemaAspectId, usize>,
    pub used: u64,
    pub head: CommitId,
    pub position: u64,
    positions: BTreeMap<CommitId, u64>,
    history: VecDeque<(u64, CommitId)>,
    pub nodes: BTreeMap<NodeId, Node>,
    pub variants: BTreeMap<ReadingKey, VecDeque<NodeId>>,
}
pub(super) struct Node {
    pub signal: NodeId,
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
                *end = Some(position - 1);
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
            head,
            areas: BTreeMap::new(),
            used: 0,
            position: 0,
            positions: BTreeMap::from([(head, 0)]),
            history: VecDeque::from([(0, head)]),
            nodes: BTreeMap::new(),
            variants: BTreeMap::new(),
        })
    }
    pub fn position_of(&self, at: CommitId) -> Option<u64> {
        self.positions.get(&at).copied()
    }
    pub fn install(&mut self, reads: &RecordedReads) -> Result<NodeId, Error> {
        let mut regions = Vec::new();
        for (i, read) in reads.reads().iter().enumerate() {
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
        self.link(Held(Arc::new(reads.routes()), Arc::new(regions)), true)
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
            anchor: None,
            changed: revision,
            changed_beyond_tolerance: revision,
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
    pub fn remove(&mut self, id: NodeId) -> Result<(), Error> {
        let Some(node) = self.nodes.remove(&id) else {
            return Ok(());
        };
        node.live.store(false, Ordering::Release);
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
        areas: Vec<crate::regions::RowCrossing>,
    ) -> Result<u64, Error> {
        self.position += 1;
        self.head = head;
        self.history.push_back((self.position, head));
        self.positions.insert(head, self.position);
        if self.history.len() > 4096
            && let Some((pos, old)) = self.history.pop_front()
            && self.position_of(old) == Some(pos)
        {
            self.positions.remove(&old);
        }
        let mut marked = BTreeSet::new();
        for key in recorded::changed(changes.iter().map(|change| change.key)) {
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
        for crossing in areas {
            let seed = ImpactSeed::Region(self.source, crossing.clone());
            let impact = self
                .graph
                .impact(
                    &[seed],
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
                let indices: Vec<_> = held
                    .1
                    .iter()
                    .filter_map(|(i, r)| crossing.crosses(r).then_some(*i))
                    .collect();
                let id = self.owners.get(&id).copied().unwrap_or(id);
                let node = self.nodes.get_mut(&id).ok_or(Error::Poisoned)?;
                if node.tracked.is_some() && !indices.is_empty() {
                    node.cross(self.position, &indices);
                    marked.insert(id);
                }
            }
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

/// Frozen reverse edges for an unpublished attempt. Only this private
/// frontier is advanced and the branch's confirmation history is untouched.
pub struct Preview {
    graph: ReadingGraph,
    id: ReadingId,
    signal: NodeId,
    basis: CommitId,
}

impl Readings {
    pub fn preview(&self, key: &ReadingKey, tried: &[ReadingId]) -> Option<Preview> {
        let branch = self.branches.get(&key.branch)?;
        let node = *branch.candidates(key).find(|&&node| {
            branch.nodes.get(&node).is_some_and(|n| {
                n.live.load(Ordering::Acquire)
                    && !tried
                        .iter()
                        .any(|id| id.node == node && id.generation == n.generation)
            })
        })?;
        let n = branch.nodes.get(&node)?;
        Some(Preview {
            graph: branch.graph.clone(),
            signal: n.signal,
            id: ReadingId {
                branch: key.branch,
                node,
                generation: n.generation,
            },
            basis: n.basis,
        })
    }
}

impl Preview {
    pub fn candidate(&self) -> (ReadingId, CommitId) {
        (self.id, self.basis)
    }
    pub fn advance(self, old: &ReadView, staged: &ReadView) -> Result<ReadsToCompare, Error> {
        let changes = crate::commit::diff_rows(old.rows(), staged.rows())?;
        let held = self
            .graph
            .peek(self.signal)
            .map_err(signal)?
            .ok_or(Error::Poisoned)?;
        if !held.1.is_empty() {
            return Ok(ReadsToCompare::All);
        }
        let mut crossed = BTreeSet::new();
        for key in recorded::changed(changes.iter().map(|change| change.key)) {
            if let Some(reads) = held.0.get(&key) {
                crossed.extend(reads);
                if crossed.len() > 64 {
                    return Ok(ReadsToCompare::All);
                }
            }
        }
        Ok(ReadsToCompare::Crossed(crossed))
    }
}
