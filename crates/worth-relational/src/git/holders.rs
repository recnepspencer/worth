//! Rebuild the holder index from merged lineage records. When two live
//! names claim one holder, keep the chosen side's name and retire the
//! other. A holder kept against its delete keeps its name. Compare both
//! sides after translating source identities.

use std::collections::{BTreeMap, BTreeSet};

use worth_value::PersistentNameId;

use super::merge::{ConflictKind, MergeConflict, Resolutions, Side};
use crate::kernel::{restore_deleted_name, Restoration};
use crate::naming::{
    held_by, holder_key, is_lineage_row, lineage_key, lineage_record, placed, release_index,
    LineageOp, NameHolder, NameState, Record,
};
use crate::rows::{Draft, NameHolderRow, RowKey, RowRead, RowSpace, StoredCell};
use crate::Error;

/// Brings `rows`' holder index in line with the lineage records in
/// `written`, which the merge of `source` into `target` wrote; a name
/// retired to settle a collision retires at branch clock `clock`.
pub fn reconcile_holders(
    rows: &mut Draft,
    sides: (&RowSpace, &RowSpace),
    remap: &dyn Fn(&mut StoredCell),
    written: &[(RowKey, Option<StoredCell>)],
    resolutions: &Resolutions,
    clock: u64,
) -> Result<Vec<MergeConflict>, Error> {
    let mut claims: BTreeMap<RowKey, (NameHolder, BTreeSet<PersistentNameId>)> = BTreeMap::new();
    for (key, after) in written.iter().filter(|(key, _)| is_lineage_row(key)) {
        if let Some(row) = sides.0.get(key)? {
            let old = Record::decode(row.cell())?;
            if let NameState::Live { holder } = old.state {
                release_index(rows, holder, old.name)?;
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
    remap: &dyn Fn(&mut StoredCell),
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

/// Retires `name`, which lost its holder to another live name or to the
/// holder's delete, noting the scopes the holder stands in after the
/// merge, when it stands, so the retired name is disclosed where its
/// holder was last placed rather than where the losing side placed it.
fn retire(rows: &mut Draft, name: PersistentNameId, clock: u64) -> Result<(), Error> {
    let mut record = lineage_record(rows, name)?.ok_or(Error::UnknownName(name))?;
    if let Some(scopes) = placed(rows, record.state.holder())? {
        record.scopes = scopes;
    }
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
    remap: &dyn Fn(&mut StoredCell),
    holder: NameHolder,
    resolutions: &Resolutions,
) -> Result<Vec<(RowKey, Option<StoredCell>)>, Error> {
    let Some(index) = holder_key(holder)
        .map(|index| keeper.row(&index))
        .transpose()?
        .flatten()
    else {
        return Ok(Vec::new());
    };
    let name = NameHolderRow::decode(&index)?.name;
    let key = lineage_key(name);
    let (Some(mut kept), Some(now)) = (keeper.row(&key)?, rows.get(&key)?) else {
        return Ok(Vec::new());
    };
    // Check the source index before translating an emitted endpoint.
    if Record::decode(&kept)?.state != (NameState::Live { holder }) {
        return Ok(Vec::new());
    }
    remap(&mut kept);
    let (record, now) = (Record::decode(&kept)?, Record::decode(&now)?);
    let NameState::Live { holder } = record.state else {
        return Ok(Vec::new());
    };
    if !restore_deleted_name(Restoration {
        key: name.to_bytes(),
        keeper: record.name.to_bytes(),
        current: now.name.to_bytes(),
        same_holder: holder == now.state.holder(),
        owner: record.owner.map(|id| id.to_le_bytes()),
        last_owner: now.owner.map(|id| id.to_le_bytes()),
        parents: record
            .parents
            .into_iter()
            .map(PersistentNameId::to_bytes)
            .collect(),
        prior_parents: now
            .parents
            .into_iter()
            .map(PersistentNameId::to_bytes)
            .collect(),
        same_history: record.kind == now.kind
            && record.scheme == now.scheme
            && record.occurrence == now.occurrence
            && record.roles == now.roles
            && record.discriminator == now.discriminator
            && record.split_origin == now.split_origin
            && record.successors == now.successors
            && record.members == now.members
            && record.anchor == now.anchor,
        retired: now.op == LineageOp::Retire && !now.state.is_live(),
        decided: resolutions.choice(&key).is_some(),
        occupied: held_by(rows, holder)?.is_some(),
    }) {
        return Ok(Vec::new());
    }
    let index = holder_key(holder).map(|index| (index, NameHolderRow { name }.cell()));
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
    remap: &dyn Fn(&mut StoredCell),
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
        release_index(rows, holder, name)?;
        Ok(None)
    } else {
        Ok(Some(MergeConflict::new(key, ConflictKind::ModifyDelete)))
    }
}
