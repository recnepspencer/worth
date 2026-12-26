//! Settled rows and the records of what each was computed from stand or
//! fall together, and a settled row never outlives a witness.

use worth_id::{EntityId, ScopeKey};

use super::integrity::dangling;
use crate::rows::{
    decode_witnesses, locate, settled_from, witness_back, witness_list, DirectoryRow, Draft,
    RowChange,
};
use crate::Error;

/// The witnesses `entity` is recorded with, none for an authored row.
fn listed(draft: &mut Draft, entity: EntityId) -> Result<Vec<EntityId>, Error> {
    let list = draft.get(&witness_list(entity))?;
    let list = list.as_ref().map(decode_witnesses).transpose()?;
    Ok(list.unwrap_or_default())
}

fn settled(at: Option<DirectoryRow>) -> bool {
    at.is_some_and(|at| at.scope == ScopeKey::WITNESSED)
}

/// A row is in the settled rows' partition exactly while it has witnesses,
/// so no authored write, merge or replay can put one there.
pub(super) fn check_partition(
    draft: &mut Draft,
    entity: EntityId,
    now: Option<DirectoryRow>,
) -> Result<(), Error> {
    match draft.contains(&witness_list(entity))? == settled(now) {
        true => Ok(()),
        false => Err(dangling(entity, "a settled row without its witnesses")),
    }
}

/// Nothing settled from `witness` is left once it goes.
pub(super) fn check_departed(draft: &mut Draft, witness: EntityId) -> Result<(), Error> {
    match draft.count(&settled_from(witness))? {
        0 => Ok(()),
        _ => Err(dangling(witness, "a row settled from a deleted entity")),
    }
}

/// One changed record against the row and the other records it belongs to.
pub(super) fn check_record(draft: &mut Draft, change: &RowChange) -> Result<(), Error> {
    let key = &change.key;
    if *key != witness_list(key.entity()) {
        let (witness, row) = (key.entity(), key.item());
        let named = listed(draft, row)?.binary_search(&witness).is_ok();
        return match (named, &change.after) {
            (true, Some(back)) if back.is_empty() => Ok(()),
            (false, None) => Ok(()),
            _ => Err(dangling(witness, "a witness record without its twin")),
        };
    }
    let row = key.entity();
    if let (Some(before), Some(after)) = (&change.before, &change.after)
        && before.cell() != after
    {
        // The identity names the witnesses, so other ones are another row.
        return Err(Error::Corrupt("a settled row changed its witnesses"));
    }
    let now = locate(draft, row)?;
    check_partition(draft, row, now)?;
    let Some(after) = &change.after else {
        let before = change.before.as_ref();
        let left = before.map(|row| decode_witnesses(row.cell())).transpose()?;
        for witness in left.into_iter().flatten() {
            if draft.contains(&witness_back(witness, row))? {
                return Err(dangling(witness, "a witness record without its twin"));
            }
        }
        return Ok(());
    };
    for witness in decode_witnesses(after)? {
        let Some(at) = locate(draft, witness)? else {
            return Err(dangling(witness, "a row settled from a deleted entity"));
        };
        if at.scope == ScopeKey::WITNESSED {
            return Err(dangling(witness, "a settled row standing as a witness"));
        }
        if !draft.contains(&witness_back(witness, row))? {
            return Err(dangling(witness, "a witness record without its twin"));
        }
    }
    Ok(())
}
