//! An ordered secondary index: entities by one field's value.

use std::ops::{Bound, RangeBounds};

use worth_id::{EntityId, TableId};
use worth_ptree::{Count, Edit, PTree};
use worth_value::{encode_key, Value};

use crate::pages::{PagedTreeStore, Pages};
use crate::Error;

pub(super) type OrderedKey = (Vec<u8>, EntityId);
pub(super) type OrderedTree = PTree<OrderedKey, (), Count, PagedTreeStore<OrderedKey, (), Count>>;

/// A field value in the ordered key grammar, prefixed by its kind so values
/// of different kinds never interleave.
pub(crate) fn ordered_bytes(value: &Value) -> Option<Vec<u8>> {
    let (kind, bytes) = match value {
        Value::Bool(v) => (0u8, encode_key(v).as_bytes().to_vec()),
        Value::Int(v) => (1, encode_key(v).as_bytes().to_vec()),
        Value::UInt(v) => (2, encode_key(v).as_bytes().to_vec()),
        Value::Text(v) => (6, encode_key(v).as_bytes().to_vec()),
        Value::Date(v) => (8, encode_key(v).as_bytes().to_vec()),
        Value::Timestamp(v) => (9, encode_key(v).as_bytes().to_vec()),
        Value::Entity(v) => (10, encode_key(v).as_bytes().to_vec()),
        Value::Name(v) => (11, encode_key(&**v).as_bytes().to_vec()),
        Value::Stamp(v) => (14, encode_key(v).as_bytes().to_vec()),
        Value::Float(_)
        | Value::Decimal(_)
        | Value::BigInt(_)
        | Value::Bytes(_)
        | Value::Blob(_)
        | Value::Secret(_) => return None,
    };
    let mut key = Vec::with_capacity(bytes.len() + 1);
    key.push(kind);
    key.extend_from_slice(&bytes);
    Some(key)
}

#[derive(Clone)]
pub(super) struct OrderedIndex(pub(super) OrderedTree);

impl OrderedIndex {
    pub(super) fn new(pages: &Pages) -> Self {
        Self(PTree::new(PagedTreeStore::over(pages)))
    }

    /// Moves each entity from its old value to its new one, in one batch.
    pub(super) fn update<'a>(
        &mut self,
        changes: impl IntoIterator<Item = (EntityId, Option<&'a Value>, Option<&'a Value>)>,
    ) -> Result<(), Error> {
        let mut edits = Vec::new();
        for (entity, before, after) in changes {
            if let Some(key) = before.and_then(ordered_bytes) {
                edits.push(Edit::Remove((key, entity)));
            }
            if let Some(key) = after.and_then(ordered_bytes) {
                edits.push(Edit::Put((key, entity), ()));
            }
        }
        self.0 = self.0.edit_batch(edits)?;
        Ok(())
    }

    /// Entities whose value lies in `range`, in value order.
    pub(super) fn range(&self, range: &KeyRange) -> Result<Vec<EntityId>, Error> {
        let mut found = Vec::new();
        self.0.visit(
            range.entries(),
            |_| true,
            |(_, entity), ()| found.push(*entity),
        )?;
        Ok(found)
    }
}

/// A range of one kind's values in the ordered key grammar. An open end
/// reaches every value of the other end's kind and no further, so a range
/// never mixes kinds; with both ends open it reaches every value.
#[derive(Clone, Debug)]
pub(crate) struct KeyRange {
    low: Bound<Vec<u8>>,
    high: Bound<Vec<u8>>,
}

impl KeyRange {
    /// `range` in key form; `None` when an end has no ordered key or the
    /// two ends are of different kinds, so the range holds no value.
    pub(crate) fn of(range: &impl RangeBounds<Value>) -> Option<Self> {
        let key = |bound: Bound<&Value>| {
            Some(match bound {
                Bound::Included(value) => Bound::Included(ordered_bytes(value)?),
                Bound::Excluded(value) => Bound::Excluded(ordered_bytes(value)?),
                Bound::Unbounded => Bound::Unbounded,
            })
        };
        let (mut low, mut high) = (key(range.start_bound())?, key(range.end_bound())?);
        let kind = |bound: &Bound<Vec<u8>>| match bound {
            Bound::Included(key) | Bound::Excluded(key) => key.first().copied(),
            Bound::Unbounded => None,
        };
        match (kind(&low), kind(&high)) {
            (Some(first), Some(last)) if first != last => return None,
            (Some(kind), None) => {
                high = kind
                    .checked_add(1)
                    .map_or(Bound::Unbounded, |next| Bound::Excluded(vec![next]));
            }
            (None, Some(kind)) => low = Bound::Included(vec![kind]),
            _ => {}
        }
        Some(Self { low, high })
    }

    /// Whether the value whose ordered key is `key` lies in the range.
    pub(crate) fn contains(&self, key: &[u8]) -> bool {
        let low = self.low.as_ref().map(Vec::as_slice);
        let high = self.high.as_ref().map(Vec::as_slice);
        (low, high).contains(key)
    }

    /// The index entries of the range's values, whichever entity holds one.
    fn entries(&self) -> (Bound<OrderedKey>, Bound<OrderedKey>) {
        let first = EntityId::new(TableId::new(0), 0, 0);
        let last = EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX);
        let low = match &self.low {
            Bound::Included(key) => Bound::Included((key.clone(), first)),
            Bound::Excluded(key) => Bound::Excluded((key.clone(), last)),
            Bound::Unbounded => Bound::Unbounded,
        };
        let high = match &self.high {
            Bound::Included(key) => Bound::Included((key.clone(), last)),
            Bound::Excluded(key) => Bound::Excluded((key.clone(), first)),
            Bound::Unbounded => Bound::Unbounded,
        };
        (low, high)
    }
}
