//! Keyed input rows and the two reverse indexes that turn a row write into
//! the nodes it may invalidate: exact readers by key and aspect, and scanned
//! key ranges by inverse predicate.

use std::collections::BTreeMap;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, HeapNodeStore, IntervalIndex, PTree, Stamped};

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

/// One input row: its value and the stamps at which it, and each interned
/// aspect of it, were last written.
#[derive(Clone, Debug)]
pub(crate) struct Row<V> {
    pub(crate) value: V,
    /// When the whole row was last written: created or rewritten in full.
    whole: Stamp,
    /// Interned aspect bit and the stamp that last wrote it, ascending.
    aspects: Vec<(u8, Stamp)>,
    newest: Stamp,
}

impl<V> Row<V> {
    pub(crate) fn created(value: V, stamp: Stamp) -> Self {
        Self {
            value,
            whole: stamp,
            aspects: Vec::new(),
            newest: stamp,
        }
    }

    /// This row rewritten to `value` at `stamp`, the `written` aspects
    /// stamped.
    pub(crate) fn rewritten(&self, value: V, written: AspectMask, stamp: Stamp) -> Self {
        let mut aspects = Vec::new();
        if written != AspectMask::ALL {
            aspects = self.aspects.clone();
            for bit in written.positions() {
                match aspects.binary_search_by_key(&bit, |(at, _)| *at) {
                    Ok(at) => aspects[at].1 = stamp,
                    Err(at) => aspects.insert(at, (bit, stamp)),
                }
            }
        }
        let whole = if written == AspectMask::ALL {
            stamp
        } else {
            self.whole
        };
        Self {
            value,
            whole,
            aspects,
            newest: stamp,
        }
    }

    /// The aspects written after `at`: every aspect if the whole row was.
    pub(crate) fn written_since(&self, at: Stamp) -> AspectMask {
        if self.whole > at {
            return AspectMask::ALL;
        }
        self.aspects
            .iter()
            .filter(|(_, stamp)| *stamp > at)
            .fold(AspectMask::EMPTY, |mask, (bit, _)| {
                mask.union(AspectMask::from_bit(*bit))
            })
    }
}

impl<V> Stamped for Row<V> {
    fn stamp(&self) -> Stamp {
        self.newest
    }
}

/// The nodes that read one row by key, bucketed by what each consumed, so a
/// write visits only readers of what it wrote: on a row a thousand nodes
/// read, a write to one aspect touches only that aspect's readers.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeyReaders {
    /// Readers of the whole row.
    whole: Vec<usize>,
    /// Readers of no aspect, only of whether the row exists.
    presence: Vec<usize>,
    /// Readers of each interned aspect, by its bit.
    aspects: BTreeMap<u8, Vec<usize>>,
}

impl KeyReaders {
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
}

/// The node at `.0` reads through its dependency numbered `.1`.
pub(crate) type RangeReader = (usize, u32);

/// One source: its rows and who reads them.
#[derive(Clone, Debug)]
pub(crate) struct Source<K, V> {
    pub(crate) rows: PTree<K, Row<V>, CountAndMaxStamp>,
    /// Nodes that read a row by key, by the aspects they consumed.
    pub(crate) readers: BTreeMap<K, KeyReaders>,
    /// Key ranges nodes scanned, found by the keys they contain.
    pub(crate) ranges: IntervalIndex<K, RangeReader>,
}

impl<K: Ord + Clone, V: Clone> Source<K, V> {
    pub(crate) fn new() -> Self {
        Self {
            rows: PTree::new(HeapNodeStore::new()),
            readers: BTreeMap::new(),
            ranges: IntervalIndex::new(HeapNodeStore::new()),
        }
    }
}
