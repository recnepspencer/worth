//! A dependent follows the final placement of its witnesses. Decide that
//! placement first, including any whole-entity restoration by a resolution.
use crate::{merge_touches::Changes, Error};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::EntityId;
use worth_relational::{
    directory_key, MergeConflict, MergeSides, RowKey, RowRead, Schema, Scope, StoredCell,
    SystemCluster, Tx, NO_ITEM,
};

fn dependent(key: &RowKey) -> EntityId {
    if key.cluster() == SystemCluster::Witnesses.id() && key.item() != NO_ITEM {
        key.item()
    } else {
        key.entity()
    }
}

pub(super) struct Retirements(BTreeMap<EntityId, BTreeSet<RowKey>>);

impl Retirements {
    /// Hold the whole dependent, including both directions of its witness
    /// records. A target edit cannot independently conflict with cleanup.
    pub(super) fn defer(
        schema: &Schema,
        sides: &MergeSides<'_>,
        keys: &mut BTreeSet<RowKey>,
        replay: Option<&BTreeSet<RowKey>>,
    ) -> Result<Self, Error> {
        let source = Changes::from_bases(sides.bases, sides.source);
        let target = Changes::from_bases(sides.bases, sides.target);
        let mut rows = BTreeMap::new();
        for key in keys.iter().filter(|k| **k == directory_key(k.entity())) {
            if (replay.is_none_or(|cleanup| cleanup.contains(key))
                && source.retired(schema, key)?)
                || target.retired(schema, key)?
            {
                rows.insert(key.entity(), BTreeSet::new());
            }
        }
        if !rows.is_empty() {
            keys.retain(|key| {
                if let Some(held) = rows.get_mut(&dependent(key))
                    && (key.bundled()
                        || *key == directory_key(key.entity())
                        || key.cluster() == SystemCluster::Witnesses.id())
                {
                    held.insert(*key);
                    return false;
                }
                true
            });
        }
        Ok(Self(rows))
    }

    pub(super) fn settle(
        self,
        tx: &mut Tx,
        sides: &MergeSides<'_>,
        writes: &mut Vec<(RowKey, Option<StoredCell>)>,
        conflicts: &mut Vec<MergeConflict>,
    ) -> Result<(), Error> {
        for (row, mut keys) in self.0 {
            let target = sides.target.placement(row)?;
            let keeper = if target.is_some() {
                sides.target
            } else {
                sides.source
            };
            let Some((_, witnesses)) = keeper.witnessed_action(row)? else {
                continue;
            };
            if missing(tx, witnesses)? {
                // A pick's delta omits fields added later on the target.
                if !sides.target_descends
                    && let Some(at) = target
                {
                    let range = RowKey::entity_range(Scope::Branch, at.cluster, row);
                    tx.edit_draft().scan(&range, |key, _| {
                        keys.insert(*key);
                    })?;
                }
                for key in keys {
                    tx.apply_witness_cleanup(key, None, false)?;
                    writes.push((key, None));
                }
            } else if target.is_none() {
                for key in keys {
                    if let Some(cell) = keeper.row(&key)? {
                        tx.edit_draft().put(key, cell.clone())?;
                        writes.push((key, Some(cell)));
                    }
                }
            }
        }
        // Independent changes to a dependent can also conflict when
        // neither side retired it relative to every common base.
        let mut kept = Vec::new();
        for conflict in conflicts.drain(..) {
            let key = conflict.row_key();
            let row = dependent(&key);
            let (target, source) = (sides.target, sides.source);
            if tx.schema().authored_witnesses(row.table())
                && let Some((_, witnesses)) = target
                    .witnessed_action(row)?
                    .or(source.witnessed_action(row)?)
                && missing(tx, witnesses)?
            {
                tx.apply_witness_cleanup(key, None, false)?;
                writes.push((key, None));
            } else {
                kept.push(conflict);
            }
        }
        *conflicts = kept;
        Ok(())
    }
}

fn missing(tx: &mut Tx, witnesses: Vec<EntityId>) -> Result<bool, Error> {
    for witness in witnesses {
        if tx.edit_draft().get(&directory_key(witness))?.is_none() {
            return Ok(true);
        }
    }
    Ok(false)
}
