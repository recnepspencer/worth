//! Region reads: a computation depends on every row that lies, or could
//! come to lie, in a region of its source. The caller's [`RegionLaw`] says
//! what a region is; the graph only keeps who read which one.
//!
//! A region carries no stamp. A commit names both images of every row it
//! moved, and each reader whose region the move crossed is made to
//! recompute in that same commit, whether or not its read found anything.

use std::convert::Infallible;
use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{Crossing, HeapNodeStore, RegionEdit, RegionIndex, RegionLaw};

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::dependency::Dep;
use crate::graph::narrow::low_u32;
use crate::graph::node::NodeId;
use crate::graph::source::SourceId;
use crate::graph::Graph;
use crate::Error;

/// The law of a graph whose reads name no region: its regions have no
/// values, so no read can record one and no commit can cross one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoRegions {}

impl RegionLaw for NoRegions {
    type Place = Infallible;
    type Region = Infallible;
    type Image = Infallible;
    type Cover = Infallible;

    fn place(region: &Infallible) -> Infallible {
        *region
    }

    fn cover(region: &Infallible) -> Infallible {
        *region
    }

    fn join(a: &Infallible, _: &Infallible) -> Infallible {
        *a
    }

    fn may_enter(image: &Infallible, _: &Infallible) -> bool {
        match *image {}
    }

    fn holds(image: &Infallible, _: &Infallible) -> bool {
        match *image {}
    }

    fn crosses(_: Option<&Infallible>, _: Option<&Infallible>, region: &Infallible) -> bool {
        match *region {}
    }
}

/// Who read each region of one source: the node at `.0` through its
/// dependency numbered `.1`.
pub(crate) type RegionReaders<G> = RegionIndex<G, (usize, u32)>;

/// Region reads of one node, linked or unlinked together so a producer of
/// many probes copies each touched path once.
pub(super) struct RegionEdits<G: RegionLaw>(Vec<(usize, RegionEdit<G, (usize, u32)>)>);

impl<G: RegionLaw> RegionEdits<G> {
    pub(super) const fn new() -> Self {
        Self(Vec::new())
    }

    pub(super) fn put(&mut self, source: usize, reader: (usize, usize), region: &Arc<G::Region>) {
        let edit = RegionEdit::Put((reader.0, low_u32(reader.1)), G::Region::clone(region));
        self.0.push((source, edit));
    }

    pub(super) fn remove(
        &mut self,
        source: usize,
        reader: (usize, usize),
        region: &Arc<G::Region>,
    ) {
        let edit = RegionEdit::Remove((reader.0, low_u32(reader.1)), G::Region::clone(region));
        self.0.push((source, edit));
    }

    /// Sources are never removed, so a read's source is always found.
    pub(super) fn apply<K, R, N: GraphStore<K, R>>(
        mut self,
        sources: &mut [super::source::SourceState<K, R, N, G>],
    ) {
        self.0.sort_by_key(|(source, _)| *source);
        let mut edits = self.0.into_iter().peekable();
        while let Some((source, first)) = edits.next() {
            let mut batch = vec![first];
            while let Some((_, edit)) = edits.next_if(|(at, _)| *at == source) {
                batch.push(edit);
            }
            if let Some(state) = sources.get_mut(source) {
                let Ok(edited) = state.regions.edit_batch(batch);
                state.regions = edited;
            }
        }
    }
}

pub(super) fn no_readers<G: RegionLaw>() -> RegionReaders<G> {
    RegionIndex::new(HeapNodeStore::new())
}

/// A region a row crossed, and the commit that moved the row.
#[derive(Debug)]
pub(super) struct RegionCrossing<G: RegionLaw> {
    pub(super) source: SourceId,
    pub(super) region: Arc<G::Region>,
    pub(super) at: Stamp,
}

/// The crossings behind one node's output. Only [`Graph::cross`] finds one,
/// so an explanation never infers a crossing from what the node read.
#[derive(Clone)]
pub(super) struct CrossingEvidence<G: RegionLaw> {
    /// The newest crossing the node has not recomputed for.
    owed: Option<Arc<RegionCrossing<G>>>,
    /// The crossing its output last changed for, if it changed for one.
    pub(super) published: Option<Arc<RegionCrossing<G>>>,
    /// The output was settled elsewhere, by an evaluation whose crossings
    /// this graph never saw.
    pub(super) unseen: bool,
}

/// One pointer in every slot, absent until there is evidence to keep.
pub(super) type Crossings<G> = Option<Arc<CrossingEvidence<G>>>;

impl<G: RegionLaw> CrossingEvidence<G> {
    /// The evidence of an output taken over from an exported graph.
    pub(super) fn hydrated<K>(deps: &[Dep<K, G>]) -> Crossings<G> {
        let reads_region = deps.iter().any(|dep| matches!(dep, Dep::Region { .. }));
        reads_region.then(|| {
            Arc::new(Self {
                owed: None,
                published: None,
                unseen: true,
            })
        })
    }

    /// Owes `source` and `region`, crossed at `at`, to the next output. The
    /// first crossing of a commit stands for all of them.
    fn owe(kept: &mut Crossings<G>, source: usize, region: &Arc<G::Region>, at: Stamp) {
        let before = kept.as_deref();
        let owed = before.and_then(|kept| kept.owed.as_ref());
        if owed.is_some_and(|owed| owed.at >= at) {
            return;
        }
        *kept = Some(Arc::new(Self {
            owed: Some(Arc::new(RegionCrossing {
                source: SourceId::new(source),
                region: Arc::clone(region),
                at,
            })),
            published: before.and_then(|kept| kept.published.clone()),
            unseen: before.is_some_and(|kept| kept.unseen),
        }));
    }

    /// The output changed: whatever is owed is what it changed for.
    pub(super) fn publish(kept: &mut Crossings<G>) {
        let owed = kept.as_ref().and_then(|kept| kept.owed.clone());
        *kept = owed.map(|owed| {
            Arc::new(Self {
                owed: Some(Arc::clone(&owed)),
                published: Some(owed),
                unseen: false,
            })
        });
    }

    /// The node recomputed, whether or not its output changed.
    pub(super) fn discharge(kept: &mut Crossings<G>) {
        if let Some(kept) = kept.as_mut().filter(|kept| kept.owed.is_some()) {
            Arc::make_mut(kept).owed = None;
        }
    }
}

/// A read a commit crossed, and its region.
pub(crate) type CrossedRead<G> = (NodeId, Arc<<G as RegionLaw>::Region>);

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Refuses crossings of a source this graph does not have.
    pub(super) fn admit_crossings(
        &self,
        crossings: &[(SourceId, Vec<Crossing<G>>)],
    ) -> Result<(), Error<N::Error>> {
        let sources = self.branch.sources.len();
        match crossings.iter().find(|(s, _)| s.index() >= sources) {
            Some((source, _)) => Err(Error::UnknownSource { source: *source }),
            None => Ok(()),
        }
    }

    /// Makes every reader whose region one of `crossings` crossed recompute,
    /// seeds it, and answers each crossed read once. A reader keeps the first
    /// region it read that this commit crossed, to explain its next output.
    pub(super) fn cross(
        &mut self,
        crossings: Vec<(SourceId, Vec<Crossing<G>>)>,
        seeds: &mut Vec<usize>,
    ) -> Vec<CrossedRead<G>> {
        let mut reads = std::collections::BTreeSet::new();
        for (source, changes) in &crossings {
            if let Some(state) = self.branch.sources.get(source.index()) {
                for change in changes {
                    let Ok(_) = state.regions.crossed(change, |reader, _| {
                        reads.insert(*reader);
                    });
                }
            }
        }
        let at = self.branch.revision;
        let mut crossed = Vec::with_capacity(reads.len());
        for (node, ordinal) in reads {
            let id = self.id(node);
            // Only live nodes are indexed, under a dependency they record.
            let Some(slot) = self.branch.slots.get_mut(node) else {
                continue;
            };
            slot.recompute = true;
            let read = slot.deps.targets.get(worth_id::u32_to_usize(ordinal));
            if let Some(Dep::Region { source, region }) = read {
                CrossingEvidence::owe(&mut slot.crossings, *source, region, at);
                crossed.push((id, Arc::clone(region)));
            }
            if seeds.last() != Some(&node) {
                seeds.push(node);
            }
        }
        crossed
    }

    /// Every region of `source` a live node reads, with its reader, below
    /// the summaries `enter` admits: for a host that attributes work to
    /// readers no change reached. Marking never asks this.
    pub fn visit_regions(
        &self,
        source: SourceId,
        enter: impl Fn(&G::Cover) -> bool,
        mut each: impl FnMut(NodeId, &G::Region),
    ) -> Result<usize, Error<N::Error>> {
        let readers = self.source_state(source.index())?.regions.tree();
        let Ok(entered) = readers.visit(
            ..,
            |cover| cover.get().is_some_and(&enter),
            |(_, (node, _)), region| each(self.id(*node), region),
        );
        Ok(entered)
    }

    /// The direct readers of a region of `source` that `change` crosses.
    pub(super) fn region_readers(
        &self,
        source: SourceId,
        change: &Crossing<G>,
        mut each: impl FnMut(usize),
    ) -> Result<(), Error<N::Error>> {
        let state = self.source_state(source.index())?;
        let Ok(_) = state.regions.crossed(change, |(node, _), _| each(*node));
        Ok(())
    }
}
