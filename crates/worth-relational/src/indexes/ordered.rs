//! An ordered secondary index: entities by one field's value.

use std::ops::{Bound, RangeBounds};

use worth_id::{EntityId, TableId};
use worth_ptree::{Count, Edit, PTree};
use worth_value::Value;

use crate::pages::{PagedTreeStore, Pages};
use crate::Error;

pub(super) fn entity_bounds() -> (EntityId, EntityId) {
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
            if let Some(key) = after.and_then(Value::ordered_key) {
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
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyRange {
    pub(crate) low: Bound<Vec<u8>>,
    pub(crate) high: Bound<Vec<u8>>,
}

impl KeyRange {
    /// `range` in key form; `None` when an end has no ordered key or the
    /// two ends are of different kinds, so the range holds no value.
    pub(crate) fn of(range: &impl RangeBounds<Value>) -> Option<Self> {
        let key = |bound: Bound<&Value>| {
            Some(match bound {
                Bound::Included(value) => Bound::Included(Value::ordered_key(value)?),
                Bound::Excluded(value) => Bound::Excluded(Value::ordered_key(value)?),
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

    pub(super) fn gap(
        key: Vec<u8>,
        end: Option<Vec<u8>>,
        predecessor: bool,
        inclusive: bool,
    ) -> Self {
        let pivot = if inclusive {
            Bound::Included(key)
        } else {
            Bound::Excluded(key)
        };
        let far = end.map_or(Bound::Unbounded, Bound::Included);
        if predecessor {
            Self {
                low: far,
                high: pivot,
            }
        } else {
            Self {
                low: pivot,
                high: far,
            }
        }
    }

    /// Whether the value whose ordered key is `key` lies in the range.
    pub(crate) fn contains(&self, key: &[u8]) -> bool {
        let low = self.low.as_ref().map(Vec::as_slice);
        let high = self.high.as_ref().map(Vec::as_slice);
        (low, high).contains(key)
    }

    /// The index entries of the range's values, whichever entity holds one.
    pub(super) fn entries(&self) -> (Bound<OrderedKey>, Bound<OrderedKey>) {
        let (first, last) = entity_bounds();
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
