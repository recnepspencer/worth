//! Who read one row by key, bucketed by what each consumed, and when the
//! row's aspects were last written while it had readers.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::Stamp;

use crate::graph::aspect::AspectMask;

/// The nodes that read one row by key, bucketed by what each consumed, so a
/// write visits only readers of what it wrote: on a row a thousand nodes
/// read, a write to one aspect touches only that aspect's readers. Beside
/// them, when the row's aspects were written while it had readers, which is
/// all a recorded read needs to tell which aspects changed since it.
///
/// The buckets sit behind their own `Arc`, so recording a write copies
/// only the stamps, never the reader lists.
#[derive(Clone, Debug)]
pub(crate) struct KeyReaders {
    buckets: Arc<Buckets>,
    /// When the row was last written whole, created or removed.
    rewritten: Stamp,
    /// When each interned aspect was last written since, by bit, ascending.
    written: Vec<(u8, Stamp)>,
}

#[derive(Clone, Debug, Default)]
struct Buckets {
    /// Readers of the whole row.
    whole: Vec<usize>,
    /// Readers of no aspect, only of whether the row exists.
    presence: Vec<usize>,
    /// Readers of each interned aspect, by its bit.
    aspects: BTreeMap<u8, Vec<usize>>,
}

impl KeyReaders {
    /// No readers yet, recording writes from `stamp` on: a read recorded
    /// before `stamp` sees every aspect as written.
    pub(crate) fn since(stamp: Stamp) -> Self {
        Self {
            buckets: Arc::default(),
            rewritten: stamp,
            written: Vec::new(),
        }
    }

    pub(crate) fn add(&mut self, node: usize, consumed: AspectMask) {
        let buckets = Arc::make_mut(&mut self.buckets);
        match consumed {
            AspectMask::ALL => buckets.whole.push(node),
            AspectMask::EMPTY => buckets.presence.push(node),
            _ => {
                for bit in consumed.positions() {
                    buckets.aspects.entry(bit).or_default().push(node);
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
        let buckets = Arc::make_mut(&mut self.buckets);
        match consumed {
            AspectMask::ALL => drop_one(&mut buckets.whole),
            AspectMask::EMPTY => drop_one(&mut buckets.presence),
            _ => {
                for bit in consumed.positions() {
                    if let Some(readers) = buckets.aspects.get_mut(&bit) {
                        drop_one(readers);
                        if readers.is_empty() {
                            buckets.aspects.remove(&bit);
                        }
                    }
                }
            }
        }
    }

    /// How many entries the buckets hold.
    pub(crate) fn len(&self) -> usize {
        let buckets = &self.buckets;
        buckets.whole.len()
            + buckets.presence.len()
            + buckets.aspects.values().map(Vec::len).sum::<usize>()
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
        let buckets = &self.buckets;
        buckets.whole.iter().for_each(|node| visit(*node));
        if presence_changed {
            buckets.presence.iter().for_each(|node| visit(*node));
        }
        if presence_changed || written == AspectMask::ALL {
            for readers in buckets.aspects.values() {
                readers.iter().for_each(|node| visit(*node));
            }
            return;
        }
        for bit in written.positions() {
            if let Some(readers) = buckets.aspects.get(&bit) {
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
