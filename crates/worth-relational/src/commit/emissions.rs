//! Diff one complete set against the current branch. The ownership rows
//! participate in the same snapshot, read fence and log as their children.

mod boundary;
mod handoff;
mod import;
pub use import::Remap;
mod landing;
mod links;
mod names;
pub(super) mod witnessed;
pub(super) use boundary::Boundary;
pub(super) use handoff::Pending;
use handoff::{slot_key, Settled};

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::Tx;
use crate::constraints::{check_shape, preview_sees};
use crate::rows::{
    aspect_key, directory_key, ownership, require, source_record, DirectoryRow, EmissionSource,
    RootRank, RowChange, RowKey, StoredCell, PRESENCE,
};
use crate::schema::{DerivedDecl, Emissions, Local, Order};
use crate::Error;

type Owned = BTreeMap<Local, EntityId>;

fn previous(tx: &mut Tx, writer: RowKey) -> Result<Owned, Error> {
    slots(tx, writer, &mut Settled::new())
}

/// The previous complete set, noting the merges its slots have settled.
fn slots(tx: &mut Tx, writer: RowKey, settled: &mut Settled) -> Result<Owned, Error> {
    let mut owned = Owned::new();
    tx.rows
        .scan_while(&writer.items_range(), false, |key, cell| {
            let slot = slot_key(*key, cell, settled)?;
            if owned.insert(slot, key.item()).is_some() {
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
    (changes, rows): &(Vec<RowChange>, crate::rows::RowSpace),
    state: &crate::derived::DerivedState,
    names: &mut Pending,
) -> Result<(), Error> {
    // A writer that moved later must disappear from the old prefix before
    // any intermediate reader runs. Only visit its own surviving postings.
    if tx.schema.staged_indexes() {
        let schema = tx.schema.clone();
        // Rebound child postings identify precisely the inherited subtrees.
        if schema.has_rank_parents() {
            for &crate::derived::Target(n, id, _) in &state.changed_targets {
                if schema.rank_parent(id.table()).is_some()
                    && schema.numbered(n)?.rank_input().is_some()
                    && state.node_of(crate::derived::Target::root(n, id)).is_some()
                    && tx.rows.base().placement(id)?.is_some()
                    && preview_sees(tx.previewer.as_ref(), id)?
                    && let (rank, Some(root)) = crate::indexes::position(&schema, rows, id)?
                {
                    let mut outputs = writers(tx, id)?;
                    outputs.retain(|(_, output)| schema.ranked_stage(*output).is_some());
                    move_descendants(tx, outputs, RootRank { root, rank })?;
                }
            }
        }
        for change in changes
            .iter()
            .filter(|c| c.before.is_some() && c.key.bundled())
        {
            let subject = change.key.entity();
            if !preview_sees(tx.previewer.as_ref(), subject)? {
                continue;
            }
            let Some([Value::UInt(rank)]) = change.after.as_ref().and_then(StoredCell::inline)
            else {
                continue;
            };
            for writer in schema.derived().iter().filter(|d| !d.emits.is_empty()) {
                if schema.derived_table(writer)? == subject.table()
                    && matches!(writer.order, Order::Ranked { field, .. } if field == change.key.aspect())
                {
                    let root = RootRank {
                        root: subject,
                        rank: *rank,
                    };
                    move_descendants(tx, vec![(subject, writer.output())], root)?;
                }
            }
        }
    }
    let deleted = changes
        .iter()
        .filter(|c| c.after.is_none() && c.key == directory_key(c.key.entity()));
    retract(tx, deleted.map(|c| c.key.entity()).collect(), names)
}

/// The outputs of `subject` that emit rows.
fn writers(tx: &Tx, subject: EntityId) -> Result<Vec<(EntityId, SchemaAspectId)>, Error> {
    let mut outputs = Vec::new();
    for writer in tx.schema.derived().iter().filter(|d| d.keyed()) {
        if tx.schema.derived_table(writer)? == subject.table() {
            outputs.push((subject, writer.output()));
        }
    }
    Ok(outputs)
}

/// Move the entire existing subtree before any reader can observe a
/// descendant at its old rank, even across several constant writers.
fn move_descendants(
    tx: &mut Tx,
    mut pending: Vec<(EntityId, SchemaAspectId)>,
    root: RootRank,
) -> Result<(), Error> {
    while let Some((subject, output)) = pending.pop() {
        let rank = Some(root);
        let image = EmissionSource { subject, rank }.cell();
        for child in previous(tx, ownership(subject, output))?.into_values() {
            tx.rows.put(source_record(child), image.clone())?;
            pending.extend(writers(tx, child)?);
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
            if schema.derived_table(writer)? != subject.table() {
                continue;
            }
            let key = ownership(subject, writer.output());
            if writer.witnessed {
                for row in previous(tx, key)?.into_values() {
                    witnessed::retire(tx, key, row)?;
                    deleted.push(row);
                }
                continue;
            }
            links::replace(tx, writer, subject, &Owned::new(), &Emissions::default())?;
            for (local, child) in slots(tx, key, &mut names.settled)? {
                names.depart(tx, key, local, child)?;
                names.unclaimed.insert(child, erase(tx, child)?);
                deleted.push(child);
            }
            names.lent.retain(|(writer, _)| *writer != key);
        }
    }
    Ok(())
}

/// Erases the rows the wave left unclaimed, and the rows they emitted.
pub(super) fn erase_unclaimed(tx: &mut Tx, names: &mut Pending) -> Result<(), Error> {
    let mut erased = Vec::new();
    for (&child, stood) in names.unclaimed.iter_mut().filter(|(_, s)| s.is_empty()) {
        *stood = erase(tx, child)?;
        erased.push(child);
    }
    retract(tx, erased, names)
}

/// Takes `child` from readers; answers where it stood. Authored links wait
/// for [`Pending::sweep`], as a later wave may claim the row.
fn erase(tx: &mut Tx, child: EntityId) -> Result<Vec<(RowKey, StoredCell)>, Error> {
    let mut stood = Vec::new();
    for key in [directory_key(child), source_record(child)] {
        stood.extend(tx.rows.get(&key)?.map(|cell| (key, cell)));
    }
    tx.erase(child)?;
    tx.rows.delete(source_record(child))?;
    Ok(stood)
}

/// The subject that emitted `row`, and its rank; none for an authored row.
fn source(tx: &mut Tx, row: EntityId) -> Result<Option<EmissionSource>, Error> {
    let cell = tx.rows.get(&source_record(row))?;
    cell.map(|cell| EmissionSource::decode(&cell)).transpose()
}

fn inherited(
    tx: &mut Tx,
    subject: EntityId,
    decl: &DerivedDecl,
    at: DirectoryRow,
) -> Result<Option<RootRank>, Error> {
    if tx.schema.emitted(subject.table()) {
        let source = source(tx, subject)?;
        Ok((source.ok_or(Error::Corrupt("missing emitted row source"))?).rank)
    } else if let Order::Ranked { field, .. } = decl.order {
        let root = if let Some(via) = tx.schema.rank_parent(subject.table()) {
            tx.rows
                .get(&aspect_key(at, subject, via))?
                .as_ref()
                .and_then(crate::rows::named)
                .ok_or(Error::Corrupt("missing rank parent"))?
        } else {
            subject
        };
        let value = tx.rows.get(&aspect_key(at, root, field))?;
        let Some([Value::UInt(rank)]) = value.as_ref().and_then(StoredCell::inline) else {
            return Err(Error::Corrupt("missing producer rank"));
        };
        Ok(Some(RootRank { root, rank: *rank }))
    } else {
        Ok(None)
    }
}

/// Where an emitted row goes; refused outside its writer's partition.
fn placement(
    tx: &Tx,
    table: TableId,
    fields: &BTreeMap<u32, StoredCell>,
    (owner, at): (EntityId, DirectoryRow),
) -> Result<DirectoryRow, Error> {
    if !tx.schema.disclosed_output(table) {
        return Ok(DirectoryRow {
            scope: at.scope,
            cluster: crate::rows::cluster_of(at.scope),
        });
    }
    let class = tx.schema.classes().child(table);
    if let Some(key) = class.and_then(|c| c.reference)
        && (fields.get(&key.get())).and_then(crate::rows::named) != Some(owner)
    {
        return Err(Error::Schema("emitted row outside writer partition"));
    }
    Ok(at)
}

/// Writes one subject's set. An omitted row is unclaimed until any set of
/// the settlement claims it, and only then keeps its links. So neither the
/// order of a wave's subjects nor that of its waves decides what returns.
pub(super) fn materialize(
    tx: &mut Tx,
    decl: &DerivedDecl,
    subject: EntityId,
    at: DirectoryRow,
    rows: &Emissions,
    names: &mut Pending,
) -> Result<(), Error> {
    if decl.witnessed {
        return witnessed::materialize(tx, decl, subject, rows, names);
    }
    let writer = ownership(subject, decl.output());
    let owner = match tx.schema.classes().child(subject.table()) {
        Some(class) => crate::constraints::owner_of(&mut tx.rows, subject, class.via, at)?,
        None => subject,
    };
    let rank = inherited(tx, subject, decl, at)?;
    let source = EmissionSource { subject, rank }.cell();
    let held = previous(tx, writer)?;
    let mut claimed = BTreeSet::new();
    for (local, fields) in &rows.rows {
        let imported = tx
            .imported
            .slots
            .get(&writer)
            .and_then(|set| set.get(local))
            .copied();
        if let Some(&child) = held.get(local) {
            if imported.is_none_or(|next| next == child) {
                continue;
            }
            // Release a superseded base occurrence through the ordinary
            // handoff so its links and lineage settle with every departure.
            names.depart(tx, writer, local.clone(), child)?;
        }
        let plan = rows.names.get(local);
        let child = match names::restored(tx, plan)?.or(imported) {
            None => names.left(tx, (writer, owner), local, plan)?,
            child => child,
        };
        if let Some(child) = child {
            if child.table().get() != local.0 {
                return Err(Error::Naming("restored name changed table"));
            }
            if !claimed.insert(child) {
                return Err(Error::Schema("emitted identity already exists"));
            }
            let place = placement(tx, child.table(), fields, (owner, at))?;
            names.claim(tx, writer, child, place)?;
            names.hold(tx, writer, local, child)?;
        }
    }
    let mut old = slots(tx, writer, &mut names.settled)?;
    let mut current = Owned::new();
    for (local, fields) in &rows.rows {
        let place = placement(tx, TableId::new(local.0), fields, (owner, at))?;
        let child = match old.remove(local) {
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
                let table = TableId::new(local.0);
                let child = if rank.is_some() && tx.schema.rank_field(table).is_some() {
                    tx.mint_ranked(table, subject, decl.output())
                } else {
                    tx.mint(table, place.scope)
                };
                tx.rows.place(child, None, place)?;
                names.hold(tx, writer, local, child)?;
                child
            }
        };
        links::disclose(tx, child, owner)?;
        current.insert(local.clone(), child);
        let record = source_record(child);
        let prior = tx.rows.get(&record)?;
        if prior.as_ref() != Some(&source) {
            tx.rows.put(record, source.clone())?;
            if let (Some(root), Some(_)) = (rank, prior) {
                let outputs = writers(tx, child)?;
                move_descendants(tx, outputs, root)?;
            }
        }
        for (&aspect, fields) in fields {
            let aspect = SchemaAspectId::new(aspect);
            let key = aspect_key(place, child, aspect);
            if tx.rows.get(&key)?.as_ref() != Some(fields) {
                check_shape(&tx.schema, child, aspect, fields)?;
                tx.note_endpoints(aspect);
                tx.rows.put(key, fields.clone())?;
            }
        }
    }
    links::replace(tx, decl, subject, &current, rows)?;
    for (local, child) in old {
        names.depart(tx, writer, local, child)?;
    }
    (names.lent).retain(|(from, local)| *from != writer || rows.rows.contains_key(local));
    names.plan((writer, rank.map_or(0, |r| r.rank)), owner, current, rows);
    Ok(())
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
