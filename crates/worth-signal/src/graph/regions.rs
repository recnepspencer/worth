//! Region reads: a computation depends on every row that lies, or could
//! come to lie, in a region of its source. The caller's [`RegionLaw`] says
//! what a region is; the graph only keeps who read which one.
//!
//! A region carries no stamp. A commit names both images of every row it
//! moved, and each reader whose region the move crossed is made to
//! recompute in that same commit, whether or not its read found anything.

use std::convert::Infallible;
use std::sync::Arc;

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
    /// seeds it, and answers each crossed read once.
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
        let mut crossed = Vec::with_capacity(reads.len());
        for (node, ordinal) in reads {
            let id = self.id(node);
            // Only live nodes are indexed, under a dependency they record.
            let Some(slot) = self.branch.slots.get_mut(node) else {
                continue;
            };
            slot.recompute = true;
            let at = worth_id::u32_to_usize(ordinal);
            if let Some(Dep::Region { region, .. }) = slot.deps.targets.get(at) {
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
