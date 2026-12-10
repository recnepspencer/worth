//! An ordered secondary index: entities by one field's value.

use std::ops::Bound;

use worth_id::EntityId;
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

    /// Entities whose value lies in `low..=high`, in value order.
    pub(super) fn range(&self, low: &Value, high: &Value) -> Result<Vec<EntityId>, Error> {
        let (Some(low), Some(high)) = (ordered_bytes(low), ordered_bytes(high)) else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        let first = (low, EntityId::new(worth_id::TableId::new(0), 0, 0));
        let last = (
            high,
            EntityId::new(worth_id::TableId::new(u32::MAX), u64::MAX, u32::MAX),
        );
        self.0.visit(
            (Bound::Included(first), Bound::Included(last)),
            |_| true,
            |(_, entity), ()| found.push(*entity),
        )?;
        Ok(found)
    }
}
