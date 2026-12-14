//! Diff one complete set against the current branch. The ownership rows
//! participate in the same snapshot, read fence and log as their children.

mod import;
pub use import::Remap;
mod links;
mod names;
pub(super) use names::Pending;

use std::collections::BTreeMap;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::Tx;
use crate::constraints::{check_shape, deletion_set, preview_sees};
use crate::rows::{
    aspect_key, directory_key, locate, ownership, require, source_record, DirectoryRow,
    EmissionSource, OwnershipRow, RootRank, RowChange, RowKey, PRESENCE,
};
use crate::schema::{DerivedDecl, Emissions, Local, Order};
use crate::Error;

type Owned = BTreeMap<Local, EntityId>;

fn previous(tx: &mut Tx, writer: RowKey) -> Result<Owned, Error> {
    let mut owned = Owned::new();
    tx.rows
        .scan_while(&writer.items_range(), false, |key, cell| {
            let id = key.item();
            let slot = (id.table().get(), OwnershipRow::decode(cell)?.0);
            if owned.insert(slot, id).is_some() {
                return Err(Error::Corrupt("duplicate emitted key"));
            }
            Ok(true)
        })?;
    Ok(owned)
}

/// Follow only the departing subjects' ownership ranges. A deleted
/// subject's node is already gone by the time outputs are reconciled.
pub(super) fn prepare_children(
    tx: &mut Tx,
    changes: &[RowChange],
    names: &mut Pending,
) -> Result<(), Error> {
    // A writer that moved later must disappear from the old prefix before
    // any intermediate reader runs. Only visit its own surviving postings.
    if tx.schema.staged_indexes() {
        let schema = tx.schema.clone();
        for change in changes
            .iter()
            .filter(|c| c.before.is_some() && c.key.bundled())
        {
            let subject = change.key.entity();
            if !preview_sees(tx.previewer.as_ref(), subject)? {
                continue;
            }
            let Some([Value::UInt(rank)]) = change.after.as_deref() else {
                continue;
            };
            for writer in schema.derived().iter().filter(|d| !d.emits.is_empty()) {
                if schema.derived_table(writer)? == subject.table()
                    && matches!(writer.order, Order::Ranked { field, .. } if field == change.key.aspect())
                {
                    move_descendants(
                        tx,
                        writer.output(),
                        RootRank {
                            root: subject,
                            rank: *rank,
                        },
                    )?;
                }
            }
        }
    }
    let deleted = changes
        .iter()
        .filter(|c| c.after.is_none() && c.key == directory_key(c.key.entity()));
    retract(tx, deleted.map(|c| c.key.entity()).collect(), names)
}

/// Move the entire existing subtree before any reader can observe a
/// descendant at its old rank, even across several constant writers.
fn move_descendants(tx: &mut Tx, writer: SchemaAspectId, root: RootRank) -> Result<(), Error> {
    let schema = tx.schema.clone();
    let mut pending = vec![(root.root, writer)];
    while let Some((parent, output)) = pending.pop() {
        let image = EmissionSource {
            subject: parent,
            rank: Some(root),
        }
        .cell();
        for child in previous(tx, ownership(parent, output))?.into_values() {
            tx.rows.put(source_record(child), image.clone())?;
            for next in schema.derived().iter().filter(|d| !d.emits.is_empty()) {
                if schema.derived_table(next)? == child.table() {
                    pending.push((child, next.output()));
                }
            }
        }
    }
    Ok(())
}

fn retract(tx: &mut Tx, mut deleted: Vec<EntityId>, names: &mut Pending) -> Result<(), Error> {
    let schema = tx.schema.clone();
    while let Some(subject) = deleted.pop() {
        if !preview_sees(tx.previewer.as_ref(), subject)? {
            continue;
        }
        for writer in schema.derived().iter().filter(|d| d.keyed()) {
            if schema.derived_table(writer)? == subject.table() {
                let key = ownership(subject, writer.output());
                let old = previous(tx, key)?;
                let (empty, plan) = (Owned::new(), Emissions::default());
                links::replace(tx, writer, subject, &old, &empty, &plan)?;
                for (local, child) in old {
                    names.depart(tx, key, local, child)?;
                    erase(tx, key, child)?;
                    deleted.push(child);
                }
            }
        }
    }
    Ok(())
}

fn erase(tx: &mut Tx, writer: RowKey, child: EntityId) -> Result<(), Error> {
    if deletion_set(&tx.schema, &mut tx.rows, child, tx.previewer.as_ref())?.len() != 1 {
        return Err(Error::Schema(
            "a producer cannot cascade into another table",
        ));
    }
    tx.rows.delete(writer.with_item(child))?;
    tx.rows.delete(source_record(child))?;
    if !tx.erase(child)?.is_empty() {
        return Err(Error::Schema(
            "retraction would erase an identified relation",
        ));
    }
    Ok(())
}

fn inherited(
    tx: &mut Tx,
    subject: EntityId,
    decl: &DerivedDecl,
    at: DirectoryRow,
) -> Result<Option<RootRank>, Error> {
    if tx.schema.emitted(subject.table()) {
        let cell = tx
            .rows
            .get(&source_record(subject))?
            .ok_or(Error::Corrupt("missing emitted row source"))?;
        Ok(EmissionSource::decode(&cell)?.rank)
    } else if let Order::Ranked { field, .. } = decl.order {
        let value = tx.rows.get(&aspect_key(at, subject, field))?;
        let Some([Value::UInt(rank)]) = value.as_deref() else {
            return Err(Error::Corrupt("missing producer rank"));
        };
        Ok(Some(RootRank {
            root: subject,
            rank: *rank,
        }))
    } else {
        Ok(None)
    }
}

pub(super) fn materialize(
    tx: &mut Tx,
    decl: &DerivedDecl,
    subject: EntityId,
    at: DirectoryRow,
    rows: &Emissions,
    names: &mut Pending,
) -> Result<(), Error> {
    let writer = ownership(subject, decl.output());
    let mut old = previous(tx, writer)?;
    let mut current = Owned::new();
    let owner = match tx.schema.classes().child(subject.table()) {
        Some(class) => crate::constraints::owner_of(&mut tx.rows, subject, class.via, at)?,
        None => subject,
    };
    let source = EmissionSource {
        subject,
        rank: inherited(tx, subject, decl, at)?,
    }
    .cell();
    for ((table, key), fields) in &rows.rows {
        let table_id = TableId::new(*table);
        let place = if tx.schema.disclosed_output(table_id) {
            if let Some(key) = tx
                .schema
                .classes()
                .child(table_id)
                .and_then(|c| c.reference)
                && fields
                    .get(&key.get())
                    .and_then(|values| crate::rows::named(values))
                    != Some(owner)
            {
                return Err(Error::Schema("emitted row outside writer partition"));
            }
            at
        } else {
            DirectoryRow {
                scope: at.scope,
                cluster: crate::rows::cluster_of(at.scope),
            }
        };
        let child = match old.remove(&(*table, key.clone())) {
            Some(child) => {
                let before = require(&mut tx.rows, child)?;
                if before != place {
                    relocate(tx, child, before, place)?;
                }
                if before.cluster == place.cluster {
                    // The image replaces all writer fields. Outputs of
                    // downstream producers still belong to their nodes.
                    for (prior, _) in tx.rows.entity_rows(child, place)? {
                        let aspect = prior.aspect();
                        if aspect != PRESENCE
                            && !fields.contains_key(&aspect.get())
                            && !tx.schema.produces(aspect)
                        {
                            tx.note_endpoints(aspect);
                            tx.rows.delete(prior)?;
                        }
                    }
                }
                child
            }
            None => {
                let local = (*table, key.clone());
                let child = match names::restored(tx, rows.names.get(&local))?
                    .or_else(|| tx.imported.slots.get(&(writer, local)).copied())
                {
                    Some(id) if id.table() == table_id => id,
                    Some(_) => return Err(Error::Naming("restored name changed table")),
                    None => tx.mint(table_id),
                };
                if locate(&mut tx.rows, child)?.is_some() {
                    return Err(Error::Schema("emitted identity already exists"));
                }
                tx.rows.place(child, None, place)?;
                tx.rows
                    .put(writer.with_item(child), OwnershipRow(key.clone()).cell())?;
                names.fresh.insert(child);
                child
            }
        };
        links::disclose(tx, child, owner)?;
        current.insert((*table, key.clone()), child);
        let record = source_record(child);
        if tx.rows.get(&record)?.as_ref() != Some(&source) {
            tx.rows.put(record, source.clone())?;
        }
        for (&aspect, fields) in fields {
            let aspect = SchemaAspectId::new(aspect);
            let key = aspect_key(place, child, aspect);
            if tx.rows.get(&key)?.as_deref() != Some(fields) {
                check_shape(&tx.schema, child, aspect, fields)?;
                tx.note_endpoints(aspect);
                tx.rows.put(key, fields.clone().into())?;
            }
        }
    }
    links::replace(tx, decl, subject, &old, &current, rows)?;
    let omitted = old.values().copied().collect();
    for (local, child) in old {
        names.depart(tx, writer, local, child)?;
        erase(tx, writer, child)?;
    }
    names.plan(writer, owner, current, rows);
    retract(tx, omitted, names)
}

fn relocate(
    tx: &mut Tx,
    child: EntityId,
    old: DirectoryRow,
    new: DirectoryRow,
) -> Result<(), Error> {
    tx.rows.place(child, Some(old), new)?;
    if old.scope != new.scope {
        tx.refresh_holder_scopes(child)?;
    }
    if old.cluster != new.cluster {
        for (key, _) in tx.rows.entity_rows(child, old)? {
            tx.rows.delete(key)?;
        }
    }
    Ok(())
}

/// Only the final images may acquire claims. This includes synthetic
/// unique projections settled after the fields they read.
pub(super) fn claims(tx: &mut Tx, changes: &[RowChange]) -> Result<(), Error> {
    let writes: Vec<_> = changes
        .iter()
        .filter(|c| {
            tx.schema.emitted(c.key.entity().table())
                && (c.key.bundled() || c.key == directory_key(c.key.entity()))
        })
        .map(|c| (c.key, c.after.clone()))
        .collect();
    crate::constraints::reclaim_merged(&tx.schema, &mut tx.rows, &writes, tx.previewer.as_ref())
}
