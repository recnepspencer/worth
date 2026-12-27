//! Which discovered edges bound the prefix: those whose writer and reader
//! are both pending. A root that enters or leaves visits only its own.
use super::Item;
use crate::rows::NO_ITEM;
use std::collections::BTreeSet;

const LEAST: Item = (0, NO_ITEM);

#[derive(Default)]
pub(super) struct Waits {
    readers: BTreeSet<(Item, Item)>,
    writers: BTreeSet<(Item, Item)>,
    /// `(partition, reader, writer)`.
    active: BTreeSet<(u64, Item, Item)>,
}

fn others(edges: &BTreeSet<(Item, Item)>, item: Item) -> impl Iterator<Item = Item> + '_ {
    let from = edges.range((item, LEAST)..);
    from.take_while(move |edge| edge.0 == item).map(|e| e.1)
}

impl Waits {
    /// Adds an edge between two roots of `partition`, if both are pending.
    pub(super) fn add(&mut self, (writer, reader): (Item, Item), partition: Option<u64>) {
        self.readers.insert((writer, reader));
        self.writers.insert((reader, writer));
        self.active.extend(partition.map(|at| (at, reader, writer)));
    }

    /// Activates the edges of `item` to the other pending roots.
    pub(super) fn enter(&mut self, item: Item, partition: u64, pending: impl Fn(&Item) -> bool) {
        let readers = others(&self.readers, item).filter(|other| pending(other));
        let readers = readers.map(|reader| (partition, reader, item));
        let writers = others(&self.writers, item).filter(|other| pending(other));
        let writers = writers.map(|writer| (partition, item, writer));
        self.active.extend(readers.chain(writers));
    }

    pub(super) fn leave(&mut self, item: Item, partition: u64) {
        for reader in others(&self.readers, item) {
            self.active.remove(&(partition, reader, item));
        }
        for writer in others(&self.writers, item) {
            self.active.remove(&(partition, item, writer));
        }
    }

    /// The rank of the first reader in `partition` still waiting.
    pub(super) fn limit(&self, partition: u64) -> Option<u64> {
        let first = self.active.range((partition, LEAST, LEAST)..).next()?;
        (first.0 == partition).then_some(first.1 .0)
    }
}
