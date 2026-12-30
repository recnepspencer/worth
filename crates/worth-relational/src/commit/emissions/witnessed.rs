//! Settles the rows a producer computed from others. Such a row is named by
//! its writer, key and witnesses, so another witness set is another row, and
//! two branches that settle the same one agree on it without a merge.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, ScopeKey, TableId};

use super::{erase, ownership, previous, Pending};
use crate::commit::Tx;
use crate::constraints::check_shape;
use crate::rows::{
    aspect_key, cluster_of, decode_witnesses, locate, source_record, witness_list, witness_records,
    DirectoryRow, EmissionSource, OwnershipRow, RowKey, PRESENCE,
};
use crate::schema::{DerivedDecl, Emissions, Local};
use crate::Error;

pub(in crate::commit) const PLACE: DirectoryRow = DirectoryRow {
    cluster: cluster_of(ScopeKey::WITNESSED),
    scope: ScopeKey::WITNESSED,
};

fn listed(tx: &mut Tx, row: EntityId) -> Result<Option<Vec<EntityId>>, Error> {
    let list = tx.rows.get(&witness_list(row))?;
    list.as_ref().map(decode_witnesses).transpose()
}

/// The authored rows behind `named`: a settled one stands for its own
/// witnesses. `None` once any of them is gone from the branch.
pub(super) fn authored(tx: &mut Tx, named: &[EntityId]) -> Result<Option<Vec<EntityId>>, Error> {
    let mut witnesses = BTreeSet::new();
    for &row in named {
        if locate(&mut tx.rows, row)?.is_none() {
            return Ok(None);
        }
        match listed(tx, row)? {
            Some(behind) => witnesses.extend(behind),
            None => {
                witnesses.insert(row);
            }
        }
    }
    Ok(Some(witnesses.into_iter().collect()))
}

fn identity(writer: RowKey, (table, key): &Local, witnesses: &[EntityId]) -> EntityId {
    let mut id = Derivation::new(Domain::Slot)
        .fixed(b"settled-row")
        .fixed(&writer.aspect().get().to_le_bytes())
        .fixed(&writer.entity().to_le_bytes())
        .framed(key.as_bytes());
    for witness in witnesses {
        id = id.fixed(&witness.to_le_bytes());
    }
    EntityId::new(TableId::new(*table), id.slot(), 0)
}

/// Resolves the authored witnesses behind `named` for retiring an already
/// materialized row, falling back to the base snapshot when a witness was
/// deleted in the current commit.
fn authored_prior(tx: &mut Tx, named: &[EntityId]) -> Result<Option<Vec<EntityId>>, Error> {
    let mut witnesses = BTreeSet::new();
    for &row in named {
        let live = locate(&mut tx.rows, row)?.is_some();
        let in_base = !live
            && tx
                .rows
                .base()
                .get(&crate::rows::directory_key(row))?
                .is_some();
        if !live && !in_base {
            return Ok(None);
        }
        let behind = match listed(tx, row)? {
            Some(list) => Some(list),
            None => tx
                .rows
                .base()
                .get(&witness_list(row))?
                .as_ref()
                .map(|atom| decode_witnesses(atom.cell()))
                .transpose()?,
        };
        match behind {
            Some(list) => witnesses.extend(list),
            None => {
                witnesses.insert(row);
            }
        }
    }
    Ok(Some(witnesses.into_iter().collect()))
}

/// Retires one previously emitted witnessed row owned by a removed or updated
/// dynamic child node in O(1), without scanning sibling rows.
pub(in crate::commit) fn retire_emitted(
    tx: &mut Tx,
    decl: &DerivedDecl,
    subject: EntityId,
    local: &Local,
    fields: &crate::schema::Fields,
    names: &mut Pending,
) -> Result<bool, Error> {
    let writer = ownership(subject, decl.output());
    let Some(list) = fields.get(&PRESENCE.get()) else {
        return Ok(false);
    };
    let named = decode_witnesses(list)?;
    let Some(witnesses) = authored_prior(tx, &named)? else {
        return Ok(false);
    };
    let row = identity(writer, local, &witnesses);
    if locate(&mut tx.rows, row)?.is_none() {
        return Ok(false);
    }
    retire(tx, writer, row)?;
    super::retract(tx, vec![row], names)?;
    Ok(true)
}

/// Retires every row `subject` still owns that none of its keyed children
/// emit in `rows`: a graph rebuilt from rows never saw the children that
/// left them.
pub(in crate::commit) fn retire_unowned(
    tx: &mut Tx,
    decl: &DerivedDecl,
    subject: EntityId,
    rows: &Emissions,
    names: &mut Pending,
) -> Result<(), Error> {
    let writer = ownership(subject, decl.output());
    let mut owned = BTreeSet::new();
    tx.rows.scan_while(&writer.items_range(), false, |key, _| {
        owned.insert(key.item());
        Ok(true)
    })?;
    for (local, fields) in rows.rows.iter() {
        let list = fields.get(&PRESENCE.get());
        let named = decode_witnesses(list.ok_or(Error::Corrupt("settled row witnesses"))?)?;
        if let Some(witnesses) = authored(tx, &named)? {
            owned.remove(&identity(writer, local, &witnesses));
        }
    }
    for row in owned {
        retire(tx, writer, row)?;
        super::retract(tx, vec![row], names)?;
    }
    Ok(())
}

/// Materializes one dynamic keyed child node's witnessed row(s) in O(1) by
/// diffing only against that child's own prior emitted rows. Returns the
/// number of rows retired without being handed off to a spawned sub-child.
pub(in crate::commit) fn materialize_child(
    tx: &mut Tx,
    decl: &DerivedDecl,
    subject: EntityId,
    prev_rows: &crate::schema::EmittedRows,
    rows: &Emissions,
    names: &mut Pending,
) -> Result<u64, Error> {
    let writer = ownership(subject, decl.output());
    let mut current = BTreeMap::new();
    for (local, fields) in rows.rows.iter() {
        let list = fields.get(&PRESENCE.get());
        let named = decode_witnesses(list.ok_or(Error::Corrupt("settled row witnesses"))?)?;
        if let Some(witnesses) = authored(tx, &named)? {
            let row = identity(writer, local, &witnesses);
            current.insert(row, (local, witnesses, fields));
        }
    }
    let mut retracted = 0u64;
    for (local, fields) in prev_rows.iter() {
        let Some(list) = fields.get(&PRESENCE.get()) else {
            continue;
        };
        let named = decode_witnesses(list)?;
        let Some(witnesses) = authored_prior(tx, &named)? else {
            continue;
        };
        let row = identity(writer, local, &witnesses);
        if !current.contains_key(&row) && locate(&mut tx.rows, row)?.is_some() {
            retire(tx, writer, row)?;
            super::retract(tx, vec![row], names)?;
            if rows.children.is_empty() {
                retracted += 1;
            }
        }
    }
    for (row, (local, witnesses, fields)) in current {
        if locate(&mut tx.rows, row)?.is_none() {
            tx.rows.place(row, None, PLACE)?;
            let source = EmissionSource {
                subject,
                rank: None,
            };
            tx.rows.put(source_record(row), source.cell())?;
            let (key, settled) = (local.1.clone(), None);
            let slot = OwnershipRow {
                key,
                settled,
                keyed: Default::default(),
            };
            tx.rows.put(writer.with_item(row), slot.cell())?;
            for (key, record) in witness_records(row, &witnesses, None) {
                tx.rows.put(key, record)?;
            }
        }
        write(tx, row, fields)?;
    }
    Ok(retracted)
}

pub(super) fn materialize(
    tx: &mut Tx,
    decl: &DerivedDecl,
    subject: EntityId,
    rows: &Emissions,
    names: &mut Pending,
) -> Result<(), Error> {
    let writer = ownership(subject, decl.output());
    let old = previous(tx, writer)?;
    let mut current = BTreeMap::new();
    for (local, fields) in rows.rows.iter() {
        let list = fields.get(&PRESENCE.get());
        let named = decode_witnesses(list.ok_or(Error::Corrupt("settled row witnesses"))?)?;
        // The writer hears nothing of a witness that is gone: its row goes.
        if let Some(witnesses) = authored(tx, &named)? {
            let row = identity(writer, local, &witnesses);
            current.insert(row, (local, witnesses, fields));
        }
    }
    for row in old.into_values().filter(|row| !current.contains_key(row)) {
        retire(tx, writer, row)?;
        super::retract(tx, vec![row], names)?;
    }
    for (row, (local, witnesses, fields)) in current {
        if locate(&mut tx.rows, row)?.is_none() {
            tx.rows.place(row, None, PLACE)?;
            let source = EmissionSource {
                subject,
                rank: None,
            };
            tx.rows.put(source_record(row), source.cell())?;
            let (key, settled) = (local.1.clone(), None);
            let slot = OwnershipRow {
                key,
                settled,
                keyed: Default::default(),
            };
            tx.rows.put(writer.with_item(row), slot.cell())?;
            for (key, record) in witness_records(row, &witnesses, None) {
                tx.rows.put(key, record)?;
            }
        }
        write(tx, row, fields)?;
    }
    Ok(())
}

/// Replaces every field the writer owns by its image.
fn write(tx: &mut Tx, row: EntityId, fields: &crate::schema::Fields) -> Result<(), Error> {
    for (key, before) in tx.rows.entity_rows(row, PLACE)? {
        let aspect = key.aspect();
        // The image always has the witnesses, under the presence aspect.
        if !fields.contains_key(&aspect.get()) && !tx.schema.produces(aspect) {
            let pair = (Some(&before), None);
            crate::constraints::sync_isolated_refs(&tx.schema, &mut tx.rows, row, aspect, pair)?;
            tx.rows.delete(key)?;
        }
    }
    for (aspect, fields) in fields.iter().filter(|(a, _)| *a != PRESENCE.get()) {
        let aspect = SchemaAspectId::new(*aspect);
        let key = aspect_key(PLACE, row, aspect);
        let before = tx.rows.get(&key)?;
        if before.as_ref() != Some(fields) {
            check_shape(&tx.schema, row, aspect, fields)?;
            let pair = (before.as_ref(), Some(fields));
            crate::constraints::sync_isolated_refs(&tx.schema, &mut tx.rows, row, aspect, pair)?;
            tx.rows.put(key, fields.clone())?;
        }
    }
    Ok(())
}

/// Removes one settled row and every record of it. No name, link or claim
/// can hold it, so nothing waits for another writer to take it over.
pub(super) fn retire(tx: &mut Tx, writer: RowKey, row: EntityId) -> Result<(), Error> {
    let witnesses = listed(tx, row)?.ok_or(Error::Corrupt("settled row witnesses"))?;
    erase(tx, row)?;
    tx.rows.delete(writer.with_item(row))?;
    forget(tx, row, &witnesses)
}

pub(in crate::commit) fn forget(
    tx: &mut Tx,
    row: EntityId,
    witnesses: &[EntityId],
) -> Result<(), Error> {
    for (key, _) in witness_records(row, witnesses, None) {
        tx.rows.delete(key)?;
    }
    Ok(())
}

/// Only the final images may acquire claims. This includes synthetic
/// unique projections settled after the fields they read.
pub(in crate::commit) fn claims(
    tx: &mut Tx,
    changes: &[crate::rows::RowChange],
) -> Result<(), Error> {
    let writes: Vec<_> = changes
        .iter()
        .filter(|c| {
            tx.schema.emitted(c.key.entity().table())
                && (c.key.bundled() || c.key == crate::rows::directory_key(c.key.entity()))
        })
        .map(|c| (c.key, c.after.clone()))
        .collect();
    crate::constraints::reclaim_merged(&tx.schema, &mut tx.rows, &writes, tx.previewer.as_ref())
}
