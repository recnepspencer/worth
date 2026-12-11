//! Posting lists of the keys each row yields. Every entity the index ever
//! held keeps one document number, so a posting is `(key, number)` and a
//! key's documents are one key range with an O(log N) count.

use std::collections::BTreeSet;

use worth_id::{usize_to_u64, EntityId};
use worth_ptree::{Count, PTree, Postings};
use worth_value::Value;

use crate::pages::{PagedTreeStore, Pages};
use crate::Error;

type Key = Vec<u8>;

/// The `numbers` entry holding the next document number to hand out, so a
/// number freed by a removed entity is never handed out again.
const NEXT: EntityId = EntityId::new(worth_id::TableId::new(u32::MAX), u64::MAX, u32::MAX);
pub(super) type PostingTree = Postings<Key, PagedTreeStore<(Key, u64), (), Count>>;
pub(super) type NumberTree = PTree<EntityId, u64, Count, PagedTreeStore<EntityId, u64, Count>>;
pub(super) type EntityTree = PTree<u64, EntityId, Count, PagedTreeStore<u64, EntityId, Count>>;

/// The distinct orderable keys of `values`, in key order.
pub(super) fn keys_of(values: &[Value]) -> BTreeSet<Key> {
    values.iter().filter_map(Value::ordered_key).collect()
}

#[derive(Clone)]
pub(super) struct MultikeySlot {
    pub(super) postings: PostingTree,
    pub(super) numbers: NumberTree,
    pub(super) entities: EntityTree,
}

impl MultikeySlot {
    pub(super) fn new(pages: &Pages) -> Self {
        Self {
            postings: Postings::new(PagedTreeStore::over(pages)),
            numbers: PTree::new(PagedTreeStore::over(pages)),
            entities: PTree::new(PagedTreeStore::over(pages)),
        }
    }

    /// Moves `entity`'s postings from the keys `before` to the keys `after`;
    /// an entity left with no keys gives up its document number.
    pub(super) fn update(
        &mut self,
        entity: EntityId,
        before: &BTreeSet<Key>,
        after: &BTreeSet<Key>,
    ) -> Result<(), Error> {
        if before == after {
            return Ok(());
        }
        let number = match self.numbers.get(&entity)? {
            Some(number) => *number,
            None => {
                let number = match self.numbers.get(&NEXT)? {
                    Some(next) => *next,
                    None => usize_to_u64(self.entities.len()),
                };
                self.numbers = self
                    .numbers
                    .insert(NEXT, number + 1)?
                    .insert(entity, number)?;
                self.entities = self.entities.insert(number, entity)?;
                number
            }
        };
        self.postings = self
            .postings
            .remove(number, before.difference(after).cloned())?
            .add(number, after.difference(before).cloned())?;
        if after.is_empty() {
            self.numbers = self.numbers.remove(&entity)?;
            self.entities = self.entities.remove(&number)?;
        }
        Ok(())
    }

    fn entities_of(&self, numbers: impl IntoIterator<Item = u64>) -> Result<Vec<EntityId>, Error> {
        let mut found = Vec::new();
        for number in numbers {
            if let Some(entity) = self.entities.get(&number)? {
                found.push(*entity);
            }
        }
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    /// Entities posted under `key`.
    pub(super) fn exact(&self, key: &Value) -> Result<Vec<EntityId>, Error> {
        let Some(key) = Value::ordered_key(key) else {
            return Ok(Vec::new());
        };
        self.entities_of(self.postings.documents(&key)?)
    }

    /// Entities posted under every key: the shortest list, each of its
    /// documents probed in the others.
    pub(super) fn all(&self, keys: &[Value]) -> Result<Vec<EntityId>, Error> {
        let Some(keys) = keys
            .iter()
            .map(Value::ordered_key)
            .collect::<Option<Vec<_>>>()
        else {
            return Ok(Vec::new());
        };
        let mut sized = Vec::with_capacity(keys.len());
        for key in keys {
            sized.push((self.postings.document_frequency(&key)?, key));
        }
        sized.sort_unstable();
        let Some(((_, shortest), rest)) = sized.split_first() else {
            return Ok(Vec::new());
        };
        let mut kept = Vec::new();
        for number in self.postings.documents(shortest)? {
            let mut everywhere = true;
            for (_, key) in rest {
                if self.postings.tree().get(&(key.clone(), number))?.is_none() {
                    everywhere = false;
                    break;
                }
            }
            if everywhere {
                kept.push(number);
            }
        }
        self.entities_of(kept)
    }

    /// Entities posted under any key.
    pub(super) fn any(&self, keys: &[Value]) -> Result<Vec<EntityId>, Error> {
        let mut numbers = BTreeSet::new();
        for key in keys.iter().filter_map(Value::ordered_key) {
            numbers.extend(self.postings.documents(&key)?);
        }
        self.entities_of(numbers)
    }

    /// Entities posted under a key in `low..=high`.
    pub(super) fn range(&self, low: &Value, high: &Value) -> Result<Vec<EntityId>, Error> {
        let (Some(low), Some(high)) = (Value::ordered_key(low), Value::ordered_key(high)) else {
            return Ok(Vec::new());
        };
        if low > high {
            return Ok(Vec::new());
        }
        let mut numbers = BTreeSet::new();
        self.postings.tree().visit(
            (low, 0)..=(high, u64::MAX),
            |_| true,
            |(_, number), ()| {
                numbers.insert(*number);
            },
        )?;
        self.entities_of(numbers)
    }
}
