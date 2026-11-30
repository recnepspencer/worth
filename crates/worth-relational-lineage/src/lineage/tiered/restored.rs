//! The rows a write replaced, and a fork behind the head that puts them back.
//!
//! Put-back rows sit in their own small map over the shared delta, so a fork
//! costs the rows it puts back at any table size. The table's first write
//! settles them into its delta.
use std::collections::BTreeMap;
use std::iter::Peekable;
use std::sync::Arc;

use worth_relational_contracts::internal_port::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;

use super::cow_map::CowMapIter;
use super::{CommitKeyedRow, TieredMap};
use crate::lineage::naming_pages::codec::NamingCodec;

/// One replaced resident slot; `None` was read from the cold base.
pub(crate) type Overwritten<K, V> = (K, Option<Arc<Option<V>>>);

impl<K: Ord + Clone, V> TieredMap<K, V> {
    /// Records the slots later writes replace, until they are taken.
    pub(crate) fn record_overwritten(&mut self) {
        self.overwritten = Some(Vec::new());
    }

    /// The slots replaced since recording began, oldest first.
    pub(crate) fn take_overwritten(&mut self) -> Vec<Overwritten<K, V>> {
        self.overwritten.take().unwrap_or_default()
    }

    pub(super) fn note_overwritten(&mut self, key: &K) {
        if let Some(overwritten) = &mut self.overwritten {
            overwritten.push((key.clone(), self.delta.get_arc(key).cloned()));
        }
    }

    /// The resident slot of `key`, put back or current.
    pub(super) fn resident_slot(&self, key: &K) -> Option<&Option<V>> {
        match self.restored.get(key) {
            Some(slot) => Some(slot),
            None => self.delta.get(key),
        }
    }

    /// Every resident slot with a key at or above `lower`, ascending.
    pub(super) fn resident_slots_from(&self, lower: &K) -> ResidentSlots<'_, K, V> {
        ResidentSlots {
            restored: self.restored.iter_from(lower).peekable(),
            delta: self.delta.iter_from(lower).peekable(),
        }
    }

    /// Every resident slot, ascending.
    pub(super) fn resident_slots(&self) -> ResidentSlots<'_, K, V> {
        ResidentSlots {
            restored: self.restored.iter().peekable(),
            delta: self.delta.iter().peekable(),
        }
    }

    /// Moves put-back rows into the delta.
    ///
    /// Complexity: O(put-back rows * log N), once.
    pub(crate) fn settle_restored(&mut self) {
        if self.restored.is_empty() {
            return;
        }
        let restored = std::mem::take(&mut self.restored);
        for (key, slot) in restored.iter_arcs() {
            // Without a base an absent row needs no tombstone.
            if slot.is_none() && self.base.is_none() {
                self.delta.remove(key);
            } else {
                self.delta.insert_arc(key.clone(), Arc::clone(slot));
            }
        }
    }
}

impl<K, V> TieredMap<K, V>
where
    K: NamingCodec + Ord + Clone,
    V: NamingCodec + CommitKeyedRow,
{
    /// Puts back the earliest of `newest_first`'s slots for each key. Every row
    /// stays resident, so moving the cold base cannot change what it reads.
    ///
    /// Complexity: O(slots * log slots), and one base row for each key the base
    /// held; independent of the table's size.
    pub(crate) fn put_back<'undo>(
        &mut self,
        newest_first: impl Iterator<Item = &'undo Overwritten<K, V>>,
    ) -> Result<(), Cause>
    where
        K: 'undo,
        V: 'undo,
    {
        let earliest: BTreeMap<&K, &Option<Arc<Option<V>>>> =
            newest_first.map(|(key, slot)| (key, slot)).collect();
        for (key, slot) in earliest {
            match slot {
                Some(slot) => self.restored.insert_arc(key.clone(), Arc::clone(slot)),
                None => {
                    let row = self.base_value(key)?;
                    self.restored.insert(key.clone(), row);
                }
            }
        }
        Ok(())
    }
}

/// A table's resident slots, put-back ones over the delta's.
pub(super) struct ResidentSlots<'map, K, V> {
    restored: Peekable<CowMapIter<'map, K, Option<V>>>,
    delta: Peekable<CowMapIter<'map, K, Option<V>>>,
}

impl<'map, K: Ord, V> Iterator for ResidentSlots<'map, K, V> {
    type Item = (&'map K, &'map Option<V>);

    fn next(&mut self) -> Option<Self::Item> {
        let Some((restored, _)) = self.restored.peek() else {
            return self.delta.next();
        };
        match self.delta.peek() {
            Some((current, _)) if current < restored => self.delta.next(),
            Some((current, _)) if current == restored => {
                self.delta.next();
                self.restored.next()
            }
            _ => self.restored.next(),
        }
    }
}
