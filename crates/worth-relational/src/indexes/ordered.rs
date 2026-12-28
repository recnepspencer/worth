//! An ordered secondary index: entities by one field's value.

use super::KeyRange;

use worth_id::{usize_to_u64, EntityId, TableId};
use worth_ptree::{Count, Edit, PTree};
use worth_value::Value;

use crate::pages::{PagedTreeStore, Pages};
use crate::rows::{stays_inline, SPILL_THRESHOLD_BYTES};
use crate::Error;

/// The longest `Bytes` or `Text` value an ordered or a unique index keys.
/// A key lives in a tree page whole, so a field long enough to spill is
/// refused as a key rather than written into one.
const MAX_ORDERED_KEY_BYTES: usize = SPILL_THRESHOLD_BYTES - 1;

/// The refusal of a value too long to key an ordered or a unique index.
pub(crate) fn key_over_budget() -> Error {
    Error::Value(worth_value::Error::OverBudget {
        what: "indexed key bytes",
        maximum: usize_to_u64(MAX_ORDERED_KEY_BYTES),
    })
}

/// The least and the greatest row an entry of any key may name.
pub(crate) fn entity_bounds() -> (EntityId, EntityId) {
    (
        EntityId::new(TableId::new(0), 0, 0),
        EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX),
    )
}

pub(super) type OrderedKey = (Vec<u8>, EntityId);
pub(super) type OrderedTree = PTree<OrderedKey, (), Count, PagedTreeStore<OrderedKey, (), Count>>;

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
            if let Some(key) = before.and_then(Value::ordered_key) {
                edits.push(Edit::Remove((key, entity)));
            }
            if after.is_some_and(|value| !stays_inline(value)) {
                return Err(key_over_budget());
            }
            if let Some(key) = after.and_then(Value::ordered_key) {
                edits.push(Edit::Put((key, entity), ()));
            }
        }
        // Prefix updates own their slot. A failed stage discards the whole
        // prefix, and the opening index remains a separate snapshot.
        let empty = PTree::new(self.0.store().clone());
        self.0 = std::mem::replace(&mut self.0, empty).edit_owned(edits)?;
        Ok(())
    }

    /// Entities whose value lies in `range`, in value order.
    pub(super) fn range(&self, range: &KeyRange) -> Result<Vec<EntityId>, Error> {
        let mut found = Vec::new();
        self.0.visit(
            range.entries(entity_bounds()),
            |_| true,
            |(_, entity), ()| found.push(*entity),
        )?;
        Ok(found)
    }
}
