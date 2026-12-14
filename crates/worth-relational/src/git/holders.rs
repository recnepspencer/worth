//! Rebuild the holder index from merged lineage records. When two live
//! names claim one holder, keep the chosen side's name and retire the
//! other. A holder kept against its delete keeps its name. Compare both
//! sides after translating source identities.

use std::collections::{BTreeMap, BTreeSet};

use worth_value::PersistentNameId;

use super::merge::{ConflictKind, MergeConflict, Resolutions, Side};
use crate::naming::{
    held_by, holder_key, is_lineage_row, lineage_key, lineage_record, LineageOp, NameHolder,
    NameState, Record,
};
use crate::rows::{Cell, Draft, NameHolderRow, RowKey, RowRead, RowSpace};
use crate::Error;

/// Brings `rows`' holder index in line with the lineage records in
/// `written`, which the merge of `source` into `target` wrote; a name
/// retired to settle a collision retires at branch clock `clock`.
pub fn reconcile_holders(
    rows: &mut Draft,
    sides: (&RowSpace, &RowSpace),
    remap: &dyn Fn(&mut Cell),
    written: &[(RowKey, Option<Cell>)],
    resolutions: &Resolutions,
    clock: u64,
) -> Result<Vec<MergeConflict>, Error> {
    let mut claims: BTreeMap<RowKey, (NameHolder, BTreeSet<PersistentNameId>)> = BTreeMap::new();
    for (key, after) in written.iter().filter(|(key, _)| is_lineage_row(key)) {
        if let Some(row) = sides.0.get(key)? {
            let old = Record::decode(row.cell())?;
            if let NameState::Live { holder } = old.state
                && let Some(index) = holder_key(holder)
            {
                release(rows, index, old.name)?;
            }
        }
        if let Some(after) = after {
            let new = Record::decode(after)?;
            if let NameState::Live { holder } = new.state
                && let Some(index) = holder_key(holder)
            {
                let claim = claims.entry(index).or_insert((holder, BTreeSet::new()));
                claim.1.insert(new.name);
            }
        }
    }
    let mut conflicts = Vec::new();
    for (index, (holder, mut names)) in claims {
        names.extend(held_by(rows, holder)?);
        let kept = match (names.len(), resolutions.choice(&index)) {
            (1, _) => names.first().copied(),
            (_, Some(side)) => chosen(sides, side, remap, holder, &names)?,
            (_, None) => None,
        };
        let Some(kept) = kept else {
            conflicts.push(MergeConflict::new(index, ConflictKind::HolderCollision));
            continue;
        };
        for loser in names.iter().filter(|name| **name != kept) {
            retire(rows, *loser, clock)?;
        }
        rows.put(index, NameHolderRow { name: kept }.cell())?;
    }
    Ok(conflicts)
}

/// Compare both sides' claims in the target holder's coordinates.
fn chosen<'a>(
    (target, source): (&RowSpace, &RowSpace),
    side: Side,
    remap: &dyn Fn(&mut Cell),
    holder: NameHolder,
    names: impl IntoIterator<Item = &'a PersistentNameId>,
) -> Result<Option<PersistentNameId>, Error> {
    let head = if side == Side::Target { target } else { source };
    for &name in names {
        if let Some(mut cell) = head.row(&lineage_key(name))? {
            if side == Side::Source {
                remap(&mut cell);
            }
            if Record::decode(&cell)?.state == (NameState::Live { holder }) {
                return Ok(Some(name));
            }
        }
    }
    Ok(None)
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
    let mut record = lineage_record(rows, name)?.ok_or(Error::UnknownName(name))?;
    record.retire(LineageOp::Retire, clock);
    rows.put(lineage_key(name), record.cell())
}

/// Puts back the live name `holder` holds on `keeper`, which the other
/// side's delete of the holder retired, and answers the rows written. Only
/// that retirement is undone: a name the merge changed otherwise, one the
/// caller decided, and a holder another name has taken stay as they are.
pub fn restore_name(
    rows: &mut Draft,
    keeper: &RowSpace,
    remap: &dyn Fn(&mut Cell),
    holder: NameHolder,
    resolutions: &Resolutions,
) -> Result<Vec<(RowKey, Option<Cell>)>, Error> {
    let Some(index) = holder_key(holder)
        .map(|index| keeper.row(&index))
        .transpose()?
        .flatten()
    else {
        return Ok(Vec::new());
    };
    let key = lineage_key(NameHolderRow::decode(&index)?.name);
    let (Some(mut kept), Some(now)) = (keeper.row(&key)?, rows.get(&key)?) else {
        return Ok(Vec::new());
    };
    remap(&mut kept);
    let (record, now) = (Record::decode(&kept)?, Record::decode(&now)?);
    let NameState::Live { holder } = record.state else {
        return Ok(Vec::new());
    };
    let mut retired = record.clone();
    retired.retire(LineageOp::Retire, now.retired);
    retired.scopes.clone_from(&now.scopes);
    if retired != now || resolutions.choice(&key).is_some() || held_by(rows, holder)?.is_some() {
        return Ok(Vec::new());
    }
    let index = holder_key(holder).map(|index| (index, NameHolderRow { name: record.name }.cell()));
    let mut written = Vec::new();
    for (key, cell) in std::iter::once((key, kept)).chain(index) {
        rows.put(key, cell.clone())?;
        written.push((key, Some(cell)));
    }
    Ok(written)
}

/// Only choosing a side that lacks this claim resolves a dead holder's
/// [`ConflictKind::ModifyDelete`]. Retire the name and release its index together.
pub fn settle_dead_name(
    rows: &mut Draft,
    sides: (&RowSpace, &RowSpace),
    remap: &dyn Fn(&mut Cell),
    name: PersistentNameId,
    resolutions: &Resolutions,
    (clock, reported): (u64, &BTreeSet<RowKey>),
) -> Result<Option<MergeConflict>, Error> {
    let key = lineage_key(name);
    let Some(NameState::Live { holder }) = lineage_record(rows, name)?.map(|r| r.state) else {
        return Ok(None);
    };
    if reported.contains(&key) {
        return Ok(None);
    }
    if let Some(side) = resolutions.choice(&key)
        && chosen(sides, side, remap, holder, &[name])?.is_none()
    {
        retire(rows, name, clock)?;
        if let Some(index) = holder_key(holder) {
            release(rows, index, name)?;
        }
        Ok(None)
    } else {
        Ok(Some(MergeConflict::new(key, ConflictKind::ModifyDelete)))
    }
}
