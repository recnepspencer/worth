//! Assign document numbers in change order. Even an assignment retired
//! before the batch ends consumes its number permanently.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, TableId};
use worth_ptree::Edit;

use super::Error;

pub(super) type Key = Vec<u8>;
pub(super) const NEXT: EntityId = EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX);

#[derive(Default)]
pub(super) struct Edits {
    pub(super) postings: Vec<Edit<(Key, u64), ()>>,
    pub(super) numbers: Vec<Edit<EntityId, u64>>,
    pub(super) entities: Vec<Edit<u64, EntityId>>,
}

pub(super) fn plan(
    changes: impl IntoIterator<Item = (EntityId, BTreeSet<Key>, BTreeSet<Key>)>,
    lookup: impl Fn(EntityId) -> Result<Option<u64>, Error>,
) -> Result<Edits, Error> {
    let mut edits = Edits::default();
    // A pending removal must shadow the old tree even on re-insertion.
    let mut pending = BTreeMap::new();
    let mut next = None;
    for (entity, before, after) in changes {
        if before == after {
            continue;
        }
        let assigned = match pending.get(&entity) {
            Some(number) => *number,
            None => lookup(entity)?,
        };
        let number = match assigned {
            Some(number) => number,
            None => {
                let number = match next {
                    Some(number) => number,
                    None => lookup(NEXT)?.unwrap_or(0),
                };
                next = Some(
                    number
                        .checked_add(1)
                        .ok_or(worth_id::Error::CounterExhausted)?,
                );
                pending.insert(entity, Some(number));
                edits.entities.push(Edit::Put(number, entity));
                number
            }
        };
        edits.postings.extend(
            before
                .difference(&after)
                .map(|key| Edit::Remove((key.clone(), number))),
        );
        edits.postings.extend(
            after
                .difference(&before)
                .map(|key| Edit::Put((key.clone(), number), ())),
        );
        if after.is_empty() {
            pending.insert(entity, None);
            edits.entities.push(Edit::Remove(number));
        }
    }
    for (entity, number) in pending {
        edits.numbers.push(match number {
            Some(number) => Edit::Put(entity, number),
            None => Edit::Remove(entity),
        });
    }
    if let Some(next) = next {
        edits.numbers.push(Edit::Put(NEXT, next));
    }
    Ok(edits)
}
