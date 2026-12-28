//! Keyed row sources: the row snapshot a branch last committed for each
//! source, how its keys sit in the snapshot's entries, and the reverse
//! indexes that turn a row change into the nodes it may invalidate: exact
//! readers by key, scanned key ranges by inverse predicate, and regions by
//! the rows that cross them.
//!
//! The rows are the caller's tree, shared by an O(1) clone: a source holds
//! no copy of any row, only the snapshot root and who read what. The
//! reverse indexes are persistent trees too, so a fork shares them whole
//! and an edit on either side copies only the path to the keys it touches.
//!
//! Beside them, the keys derived nodes produce: a persistent map from each
//! produced key to its producer, shared whole by a fork. A read of a
//! produced key is a read of its producer's settled output, never of the
//! snapshot's row at that key.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_ptree::{
    Count, CountAndMaxStamp, Edit, HeapNodeStore, IntervalEdit, IntervalIndex, NodeStore, PTree,
    RegionEdit, RegionLaw,
};

use crate::graph::layout::SourceLayout;
use crate::graph::ordered_set::OrderedSet;
use crate::graph::regions::{no_readers, RegionReaders};

pub use crate::ids::SourceId;

/// The node at `.0` reads through its dependency numbered `.1`.
type RangeReader = (usize, u32);

/// The nodes that read one key, as a persistent set: adding or removing
/// one reader of a key a thousand nodes read copies one path of it.
pub(crate) type KeyReaders = OrderedSet<usize>;

/// Who read each key of one source, by key.
pub(crate) type ReaderIndex<K> = PTree<K, Arc<KeyReaders>, Count>;

/// A produced key's producer slot, and which of its produced rows it is.
pub(crate) type Producer = (usize, u32);

/// The producer of each produced key of one source.
type ProducedKeys<K> = PTree<K, Producer, Count>;

/// One source on one branch: the committed row snapshot and who reads it.
/// Cloning shares the snapshot, both indexes and every row.
pub(crate) struct SourceState<K, R, N, G: RegionLaw>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    pub(crate) rows: PTree<K, R, CountAndMaxStamp, N>,
    /// Which entry of `rows` holds each key.
    pub(crate) layout: SourceLayout<K, R>,
    /// Nodes that read a row by key.
    pub(crate) readers: ReaderIndex<K>,
    /// Key ranges nodes scanned, found by the keys they contain.
    pub(crate) ranges: IntervalIndex<K, RangeReader>,
    /// Regions nodes read, found by the rows that move through them.
    pub(super) regions: RegionReaders<G>,
    /// The keys derived nodes produce, to their producers.
    pub(super) produced: ProducedKeys<K>,
}

impl<K, R, N, G: RegionLaw> Clone for SourceState<K, R, N, G>
where
    K: Clone,
    N: NodeStore<K, R, CountAndMaxStamp> + Clone,
{
    fn clone(&self) -> Self {
        Self {
            rows: self.rows.clone(),
            layout: self.layout,
            readers: self.readers.clone(),
            ranges: self.ranges.clone(),
            regions: self.regions.clone(),
            produced: self.produced.clone(),
        }
    }
}

impl<K: Ord + Clone, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw>
    SourceState<K, R, N, G>
{
    pub(crate) fn new(rows: PTree<K, R, CountAndMaxStamp, N>, layout: SourceLayout<K, R>) -> Self {
        Self {
            rows,
            layout,
            readers: PTree::new(HeapNodeStore::new()),
            ranges: IntervalIndex::new(HeapNodeStore::new()),
            regions: no_readers(),
            produced: PTree::new(HeapNodeStore::new()),
        }
    }

    /// The producer of `key`, if a derived node produces it.
    pub(crate) fn producer_of(&self, key: &K) -> Option<Producer> {
        if self.produced.is_empty() {
            return None;
        }
        let Ok(found) = self.produced.get(key);
        found.map(|producer| *producer)
    }

    /// The reverse-index seeds of a change to an unproduced key.
    pub(super) fn readers_at(&self, key: &K, mut each: impl FnMut(usize, Option<u32>)) {
        if let Some(readers) = self.readers_of(key) {
            readers.iter().for_each(|node| each(node, None));
        }
        let Ok(_) = self
            .ranges
            .stab(key, |(node, ordinal), _, _| each(*node, Some(*ordinal)));
    }

    /// Who read `key`, shared with the index.
    pub(super) fn readers_of(&self, key: &K) -> Option<Arc<KeyReaders>> {
        let Ok(found) = self.readers.get(key);
        found.map(|readers| Arc::clone(&readers))
    }
}

/// Changes to one source's reverse indexes, in settlement order. In
/// particular a shared key gets one reader-set edit for the entire fanout.
pub(super) struct ReaderStage<K, G: RegionLaw> {
    pub(super) points: BTreeMap<K, Vec<Edit<usize, ()>>>,
    pub(super) ranges: Vec<IntervalEdit<K, RangeReader>>,
    pub(super) regions: Vec<RegionEdit<G, RangeReader>>,
}

impl<K, G: RegionLaw> Default for ReaderStage<K, G> {
    fn default() -> Self {
        Self {
            points: BTreeMap::new(),
            ranges: Vec::new(),
            regions: Vec::new(),
        }
    }
}

impl<K: Ord + Clone, G: RegionLaw> ReaderStage<K, G> {
    pub(super) fn apply<R, N: NodeStore<K, R, CountAndMaxStamp>>(
        self,
        state: &mut SourceState<K, R, N, G>,
    ) {
        if !self.points.is_empty() {
            let edits = self.points.into_iter().map(|(key, changes)| {
                let mut readers = state.readers_of(&key).unwrap_or_default();
                Arc::make_mut(&mut readers).edit(changes);
                if readers.is_empty() {
                    Edit::Remove(key)
                } else {
                    Edit::Put(key, readers)
                }
            });
            let Ok(edited) = state.readers.edit_batch(edits);
            state.readers = edited;
        }
        if !self.ranges.is_empty() {
            let Ok(edited) = state.ranges.edit_batch(self.ranges);
            state.ranges = edited;
        }
        if !self.regions.is_empty() {
            let Ok(edited) = state.regions.edit_batch(self.regions);
            state.regions = edited;
        }
    }
}
