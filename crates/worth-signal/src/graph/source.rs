//! Keyed row sources: the row snapshot a branch last committed for each
//! source, and the two reverse indexes that turn a row change into the
//! nodes it may invalidate: exact readers by key and aspect, and scanned key
//! ranges by inverse predicate.
//!
//! The rows are the caller's tree, shared by an O(1) clone: a source holds
//! no copy of any row, only the snapshot root and who read what.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, HeapNodeStore, IntervalIndex, NodeStore, PTree};

use crate::graph::aspect::AspectMask;

/// A keyed source of input rows in a [`Graph`](crate::Graph).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SourceId(u32);

impl SourceId {
    pub(crate) fn new(index: usize) -> Self {
        Self(index as u32)
    }

    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// The nodes that read one row by key, bucketed by what each consumed, so a
/// write visits only readers of what it wrote: on a row a thousand nodes
/// read, a write to one aspect touches only that aspect's readers. Beside
/// them, when the row's aspects were written while it had readers, which is
/// all a recorded read needs to tell which aspects changed since it.
#[derive(Clone, Debug)]
pub(crate) struct KeyReaders {
    /// Readers of the whole row.
    whole: Vec<usize>,
    /// Readers of no aspect, only of whether the row exists.
    presence: Vec<usize>,
    /// Readers of each interned aspect, by its bit.
    aspects: BTreeMap<u8, Vec<usize>>,
    /// When the row was last written whole, created or removed.
    rewritten: Stamp,
    /// When each interned aspect was last written since, by bit, ascending.
    written: Vec<(u8, Stamp)>,
}

impl KeyReaders {
    /// No readers yet, recording writes from `stamp` on: a read recorded
    /// before `stamp` sees every aspect as written.
    pub(crate) fn since(stamp: Stamp) -> Self {
        Self {
            whole: Vec::new(),
            presence: Vec::new(),
            aspects: BTreeMap::new(),
            rewritten: stamp,
            written: Vec::new(),
        }
    }

    pub(crate) fn add(&mut self, node: usize, consumed: AspectMask) {
        match consumed {
            AspectMask::ALL => self.whole.push(node),
            AspectMask::EMPTY => self.presence.push(node),
            _ => {
                for bit in consumed.positions() {
                    self.aspects.entry(bit).or_default().push(node);
                }
            }
        }
    }

    pub(crate) fn remove(&mut self, node: usize, consumed: AspectMask) {
        let drop_one = |readers: &mut Vec<usize>| {
            if let Some(at) = readers.iter().position(|reader| *reader == node) {
                readers.swap_remove(at);
            }
        };
        match consumed {
            AspectMask::ALL => drop_one(&mut self.whole),
            AspectMask::EMPTY => drop_one(&mut self.presence),
            _ => {
                for bit in consumed.positions() {
                    if let Some(readers) = self.aspects.get_mut(&bit) {
                        drop_one(readers);
                        if readers.is_empty() {
                            self.aspects.remove(&bit);
                        }
                    }
                }
            }
        }
    }

    /// How many entries the buckets hold.
    pub(crate) fn len(&self) -> usize {
        self.whole.len() + self.presence.len() + self.aspects.values().map(Vec::len).sum::<usize>()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Calls `visit` for each reader a write of `written` may invalidate,
    /// visiting no other reader: every reader if the row appeared or
    /// vanished, else whole-row readers and those of a written aspect.
    pub(crate) fn visit(
        &self,
        written: AspectMask,
        presence_changed: bool,
        mut visit: impl FnMut(usize),
    ) {
        self.whole.iter().for_each(|node| visit(*node));
        if presence_changed {
            self.presence.iter().for_each(|node| visit(*node));
        }
        if presence_changed || written == AspectMask::ALL {
            for readers in self.aspects.values() {
                readers.iter().for_each(|node| visit(*node));
            }
            return;
        }
        for bit in written.positions() {
            if let Some(readers) = self.aspects.get(&bit) {
                readers.iter().for_each(|node| visit(*node));
            }
        }
    }

    /// Records a commit at `stamp` that wrote `written` of the row, or
    /// created or removed it.
    pub(crate) fn record(&mut self, written: AspectMask, presence_changed: bool, stamp: Stamp) {
        if presence_changed || written == AspectMask::ALL {
            self.rewritten = stamp;
            self.written.clear();
            return;
        }
        for bit in written.positions() {
            match self.written.binary_search_by_key(&bit, |(at, _)| *at) {
                Ok(at) => self.written[at].1 = stamp,
                Err(at) => self.written.insert(at, (bit, stamp)),
            }
        }
    }

    /// The aspects written after `at` of a row now stamped `stamp`: none if
    /// the row is no newer than `at`, and every aspect if it is newer but
    /// no recorded write explains it, so an unrecorded write is never
    /// taken for no write.
    pub(crate) fn written_since(&self, at: Stamp, stamp: Stamp) -> AspectMask {
        if stamp <= at {
            return AspectMask::EMPTY;
        }
        if self.rewritten > at {
            return AspectMask::ALL;
        }
        let mask = self
            .written
            .iter()
            .filter(|(_, written)| *written > at)
            .fold(AspectMask::EMPTY, |mask, (bit, _)| {
                mask.union(AspectMask::from_bit(*bit))
            });
        if mask.is_empty() {
            AspectMask::ALL
        } else {
            mask
        }
    }
}

/// The node at `.0` reads through its dependency numbered `.1`.
pub(crate) type RangeReader = (usize, u32);

/// One source on one branch: the committed row snapshot and who reads it.
/// Cloning shares the snapshot, both indexes and every row.
pub(crate) struct SourceState<K, R, N>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    pub(crate) rows: PTree<K, R, CountAndMaxStamp, N>,
    /// Nodes that read a row by key, by the aspects they consumed.
    pub(crate) readers: Arc<BTreeMap<K, KeyReaders>>,
    /// Key ranges nodes scanned, found by the keys they contain.
    pub(crate) ranges: IntervalIndex<K, RangeReader>,
}

impl<K, R, N> Clone for SourceState<K, R, N>
where
    K: Clone,
    N: NodeStore<K, R, CountAndMaxStamp> + Clone,
{
    fn clone(&self) -> Self {
        Self {
            rows: self.rows.clone(),
            readers: Arc::clone(&self.readers),
            ranges: self.ranges.clone(),
        }
    }
}

impl<K: Ord + Clone, R, N: NodeStore<K, R, CountAndMaxStamp>> SourceState<K, R, N> {
    pub(crate) fn new(rows: PTree<K, R, CountAndMaxStamp, N>) -> Self {
        Self {
            rows,
            readers: Arc::new(BTreeMap::new()),
            ranges: IntervalIndex::new(HeapNodeStore::new()),
        }
    }
}
