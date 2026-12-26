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
    Count, CountAndMaxStamp, Edit, HeapNodeStore, IntervalIndex, NodeStore, PTree, RegionLaw,
};

use crate::graph::layout::SourceLayout;
use crate::graph::narrow::low_u32;
use crate::graph::ordered_set::OrderedSet;
use crate::graph::regions::{no_readers, RegionReaders};

/// A keyed source of input rows in a [`Graph`](crate::Graph).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SourceId(u32);

impl SourceId {
    pub(crate) fn new(index: usize) -> Self {
        Self(low_u32(index))
    }

    pub(crate) fn index(self) -> usize {
        worth_id::u32_to_usize(self.0)
    }
}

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

/// Reader-index edits gathered across one operation and applied as one
/// batch per source, so the operation copies each touched path once.
pub(crate) struct ReaderStage<K> {
    touched: BTreeMap<(usize, K), KeyReaders>,
}

impl<K: Ord + Clone> ReaderStage<K> {
    pub(crate) fn new() -> Self {
        Self {
            touched: BTreeMap::new(),
        }
    }

    /// The readers of `key` in `source` as staged, starting from the index.
    /// Sources are never removed, so a staged source is always found.
    pub(crate) fn entry<R, N, G: RegionLaw>(
        &mut self,
        sources: &[SourceState<K, R, N, G>],
        source: usize,
        key: &K,
    ) -> &mut KeyReaders
    where
        N: NodeStore<K, R, CountAndMaxStamp>,
    {
        self.touched
            .entry((source, key.clone()))
            .or_insert_with(
                || match sources.get(source).and_then(|state| state.readers_of(key)) {
                    Some(readers) => KeyReaders::clone(&readers),
                    None => KeyReaders::new(),
                },
            )
    }

    /// The staged readers of `key` in `source`, or `None` if no node reads
    /// it.
    pub(crate) fn existing<R, N, G: RegionLaw>(
        &mut self,
        sources: &[SourceState<K, R, N, G>],
        source: usize,
        key: &K,
    ) -> Option<&mut KeyReaders>
    where
        N: NodeStore<K, R, CountAndMaxStamp>,
    {
        let at = (source, key.clone());
        if !self.touched.contains_key(&at) {
            let readers = sources.get(source)?.readers_of(key)?;
            self.touched.insert(at.clone(), KeyReaders::clone(&readers));
        }
        self.touched.get_mut(&at)
    }

    /// Writes every staged entry back, dropping keys no node reads any more.
    pub(crate) fn apply<R, N, G: RegionLaw>(self, sources: &mut [SourceState<K, R, N, G>])
    where
        N: NodeStore<K, R, CountAndMaxStamp>,
    {
        let mut by_source: BTreeMap<usize, Vec<Edit<K, Arc<KeyReaders>>>> = BTreeMap::new();
        for ((source, key), readers) in self.touched {
            let edit = match readers.is_empty() {
                true => Edit::Remove(key),
                false => Edit::Put(key, Arc::new(readers)),
            };
            by_source.entry(source).or_default().push(edit);
        }
        for (source, edits) in by_source {
            let Some(state) = sources.get_mut(source) else {
                continue;
            };
            let Ok(edited) = state.readers.edit_batch(edits);
            state.readers = edited;
        }
    }
}
