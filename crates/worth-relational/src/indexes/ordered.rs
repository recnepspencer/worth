//! An ordered secondary index: entities by one field's value.

use std::ops::Bound;

use worth_id::EntityId;
use worth_ptree::{Count, Edit, HeapNodeStore, PTree};
use worth_value::{encode_key, Value};

/// A field value in the ordered key grammar, prefixed by its kind so values
/// of different kinds never interleave.
pub(super) fn ordered_bytes(value: &Value) -> Option<Vec<u8>> {
    let (kind, bytes) = match value {
        Value::Bool(v) => (0u8, encode_key(v).as_bytes().to_vec()),
        Value::Int(v) => (1, encode_key(v).as_bytes().to_vec()),
        Value::UInt(v) => (2, encode_key(v).as_bytes().to_vec()),
        Value::Text(v) => (6, encode_key(v).as_bytes().to_vec()),
        Value::Date(v) => (8, encode_key(v).as_bytes().to_vec()),
        Value::Timestamp(v) => (9, encode_key(v).as_bytes().to_vec()),
        Value::Entity(v) => (10, encode_key(v).as_bytes().to_vec()),
        Value::Name(v) => (11, encode_key(v).as_bytes().to_vec()),
        Value::Stamp(v) => (14, encode_key(v).as_bytes().to_vec()),
        _ => return None,
    };
    let mut key = Vec::with_capacity(bytes.len() + 1);
    key.push(kind);
    key.extend_from_slice(&bytes);
    Some(key)
}

#[derive(Clone)]
pub(super) struct OrderedIndex(PTree<(Vec<u8>, EntityId), (), Count>);

impl Default for OrderedIndex {
    fn default() -> Self {
        Self(PTree::new(HeapNodeStore::new()))
    }
}

impl OrderedIndex {
    pub(super) fn update(
        &mut self,
        entity: EntityId,
        before: Option<&Value>,
        after: Option<&Value>,
    ) {
        let mut edits = Vec::with_capacity(2);
        if let Some(key) = before.and_then(ordered_bytes) {
            edits.push(Edit::Remove((key, entity)));
        }
        if let Some(key) = after.and_then(ordered_bytes) {
            edits.push(Edit::Put((key, entity), ()));
        }
        self.0.edit_batch(edits);
    }

    /// Entities whose value lies in `low..=high`, in value order.
    pub(super) fn range(&self, low: &Value, high: &Value) -> Vec<EntityId> {
        let (Some(low), Some(high)) = (ordered_bytes(low), ordered_bytes(high)) else {
            return Vec::new();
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
            |(_, entity), _| found.push(*entity),
        );
        found
    }
}
