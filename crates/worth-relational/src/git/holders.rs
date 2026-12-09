//! The holder index of a merge. Holder-index rows are never merged as
//! rows: each follows from the lineage records the merge decided, so the
//! index can never disagree with the records, keep a holder pointing at a
//! name that moved away, or lose a holder a merged name now has. Two live
//! names claiming one holder is a conflict the caller resolves by side:
//! the holder keeps the name that side gave it, and the other retires.

use std::collections::{BTreeMap, BTreeSet};

use worth_value::PersistentNameId;

use super::merge::{ConflictKind, MergeConflict, Resolutions, Side};
use crate::naming::{holder_key, is_lineage_row, lineage_key, LineageOp, NameHolder, Record};
use crate::rows::{Cell, Draft, NameHolderRow, RowKey, RowSpace};
use crate::Error;

/// Brings `rows`' holder index in line with the lineage records in
/// `written`, which the merge of `source` into `target` wrote; a name
/// retired to settle a collision retires at branch clock `clock`.
pub(crate) fn reconcile_holders(
    rows: &mut Draft,
    sides: (&RowSpace, &RowSpace),
    written: &[(RowKey, Option<Cell>)],
    resolutions: &Resolutions,
    clock: u64,
) -> Result<Vec<MergeConflict>, Error> {
    let (target, source) = sides;
    let mut claims: BTreeMap<RowKey, (NameHolder, BTreeSet<PersistentNameId>)> = BTreeMap::new();
    for (key, after) in written.iter().filter(|(key, _)| is_lineage_row(key)) {
        if let Some(row) = target.get(key)? {
            let old = Record::decode(row.cell())?;
            if let Some(index) = holder_key(old.holder).filter(|_| old.live) {
                release(rows, index, old.name)?;
            }
        }
        if let Some(after) = after {
            let new = Record::decode(after)?;
            if let Some(index) = holder_key(new.holder).filter(|_| new.live) {
                let claim = claims.entry(index).or_insert((new.holder, BTreeSet::new()));
                claim.1.insert(new.name);
            }
        }
    }
    let mut conflicts = Vec::new();
    for (index, (holder, mut names)) in claims {
        if let Some(cell) = rows.get(&index)? {
            let staying = NameHolderRow::decode(&cell)?.name;
            if live_on(rows, staying, holder)? {
                names.insert(staying);
            }
        }
        let kept = match (names.len(), resolutions.choice(&index)) {
            (1, _) => names.first().copied(),
            (_, Some(side)) => {
                let chosen = match side {
                    Side::Target => target.get(&index)?,
                    Side::Source => source.get(&index)?,
                };
                match chosen {
                    Some(row) => Some(NameHolderRow::decode(row.cell())?.name)
                        .filter(|name| names.contains(name)),
                    None => None,
                }
            }
            (_, None) => None,
        };
        let Some(kept) = kept else {
            conflicts.push(MergeConflict {
                key: index,
                kind: ConflictKind::HolderCollision,
            });
            continue;
        };
        for loser in names.iter().filter(|name| **name != kept) {
            retire(rows, *loser, clock)?;
        }
        rows.put(index, NameHolderRow { name: kept }.cell())?;
    }
    Ok(conflicts)
}

fn record(rows: &mut Draft, name: PersistentNameId) -> Result<Option<Record>, Error> {
    rows.get(&lineage_key(name))?
        .map(|cell| Record::decode(&cell))
        .transpose()
}

fn live_on(rows: &mut Draft, name: PersistentNameId, holder: NameHolder) -> Result<bool, Error> {
    Ok(record(rows, name)?.is_some_and(|record| record.live && record.holder == holder))
}

/// Clears index row `index` if it still points at `name`.
fn release(rows: &mut Draft, index: RowKey, name: PersistentNameId) -> Result<(), Error> {
    match rows.get(&index)? {
        Some(cell) if NameHolderRow::decode(&cell)?.name == name => rows.delete(index),
        _ => Ok(()),
    }
}

/// Retires `name`, which lost its holder to another live name.
fn retire(rows: &mut Draft, name: PersistentNameId, clock: u64) -> Result<(), Error> {
    let Some(mut record) = record(rows, name)? else {
        return Err(Error::UnknownName(name));
    };
    (record.op, record.live, record.retired) = (LineageOp::Retire, false, clock);
    rows.put(lineage_key(name), record.cell())
}

/// The live name `holder` holds, by its index row.
pub(crate) fn held_by(
    rows: &mut Draft,
    holder: NameHolder,
) -> Result<Option<PersistentNameId>, Error> {
    let Some(index) = holder_key(holder) else {
        return Ok(None);
    };
    let Some(cell) = rows.get(&index)? else {
        return Ok(None);
    };
    let name = NameHolderRow::decode(&cell)?.name;
    Ok(live_on(rows, name, holder)?.then_some(name))
}

/// Settles live `name`, whose holder the merge left dead: the side that
/// removed the holder never gave it this name, so keeping it is a
/// [`ConflictKind::ModifyDelete`] on its lineage row, resolved only by the
/// side whose lineage row has no such name, which retires it at `clock`
/// and drops its index row. A lineage row in `reported` is already a
/// conflict and is not reported again.
pub(crate) fn settle_dead_name(
    rows: &mut Draft,
    sides: (&RowSpace, &RowSpace),
    name: PersistentNameId,
    resolutions: &Resolutions,
    (clock, reported): (u64, &BTreeSet<RowKey>),
) -> Result<Option<MergeConflict>, Error> {
    let key = lineage_key(name);
    let Some(live) = record(rows, name)?.filter(|record| record.live) else {
        return Ok(None);
    };
    if reported.contains(&key) {
        return Ok(None);
    }
    let named = |side: &RowSpace| -> Result<bool, Error> {
        Ok(match side.get(&key)? {
            Some(row) => {
                let record = Record::decode(row.cell())?;
                record.live && record.holder == live.holder
            }
            None => false,
        })
    };
    let kept = match resolutions.choice(&key) {
        Some(Side::Target) => named(sides.0)?,
        Some(Side::Source) => named(sides.1)?,
        None => true,
    };
    if kept {
        return Ok(Some(MergeConflict {
            key,
            kind: ConflictKind::ModifyDelete,
        }));
    }
    retire(rows, name, clock)?;
    match holder_key(live.holder) {
        Some(index) => release(rows, index, name).map(|()| None),
        None => Ok(None),
    }
}
