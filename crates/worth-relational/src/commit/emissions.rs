//! Diff one complete set against the current branch. The ownership rows
//! participate in the same snapshot, read fence and log as their children.

mod birth;
mod boundary;
mod cohort;
pub(super) mod groups;
mod handoff;
mod import;
pub use import::Remap;
mod landing;
mod links;
pub(super) use links::check_replayed_requests;
mod names;
mod reservations;
mod split;
mod transfers;
mod write;
pub(super) use write::materialize;
pub(super) mod witnessed;
pub(super) use boundary::{Boundary, Writers};
pub(super) use handoff::Pending;
use handoff::{slot_key, Settled};

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::Tx;
use crate::constraints::{preview_sees, sync_isolated_refs};
use crate::rows::{
    aspect_key, directory_key, ownership, source_record, DirectoryRow, EmissionSource, RootRank,
    RowChange, RowKey, StoredCell, PRESENCE,
};
use crate::schema::{DerivedDecl, Emissions, Local, Order};
use crate::Error;

type Owned = BTreeMap<Local, EntityId>;

fn previous(tx: &mut Tx, writer: RowKey) -> Result<Owned, Error> {
    slots(tx, writer, &mut Settled::new())
}

/// The previous complete set, noting the merges its slots have settled.
fn slots(tx: &mut Tx, writer: RowKey, settled: &mut Settled) -> Result<Owned, Error> {
    owned_rows(&mut tx.rows, writer, settled)
}

fn owned_rows(
    rows: &mut crate::rows::Draft,
    writer: RowKey,
    settled: &mut Settled,
) -> Result<Owned, Error> {
    let mut owned = Owned::new();
    rows.scan_while(&writer.items_range(), false, |key, cell| {
        if key.item() == crate::rows::NO_ITEM {
            return Ok(true);
        }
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
    (changes, rows): (&[RowChange], &crate::rows::RowSpace),
    state: &crate::derived::DerivedState,
    names: &mut Pending,
) -> Result<(), Error> {
    // A writer that moved later must disappear from the old prefix before
    // any intermediate reader runs. Only visit its own surviving postings.
    if tx.schema.staged_indexes() {
        let schema = tx.schema.clone();
        // Rebound child postings identify precisely the inherited subtrees.
        if schema.has_rank_parents() {
            for crate::derived::Target(n, id, _) in state.changed_targets.iter() {
                if schema.rank_parent(id.table()).is_some()
                    && schema.numbered(n)?.rank_input().is_some()
                    && state.node_of(crate::derived::Target::root(n, id)).is_some()
                    && tx.rows.base().placement(id)?.is_some()
                    && preview_sees(tx.previewer.as_ref(), id)?
                    && let (rank, Some(root)) = crate::indexes::position(&schema, rows, id)?
                {
                    let mut outputs = writers(tx, id);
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
            for (_, writer) in schema.derived_for_table(subject.table()) {
                if !writer.emits.is_empty()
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
fn writers(tx: &Tx, subject: EntityId) -> Vec<(EntityId, SchemaAspectId)> {
    tx.schema
        .derived_for_table(subject.table())
        .filter(|(_, d)| d.keyed())
        .map(|(_, d)| (subject, d.output()))
        .collect()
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
            pending.extend(writers(tx, child));
        }
    }
    Ok(())
}

fn retract(tx: &mut Tx, mut deleted: Vec<EntityId>, names: &mut Pending) -> Result<(), Error> {
    let schema = tx.schema.clone();
    let mut cancelled = BTreeSet::new();
    while let Some(subject) = deleted.pop() {
        if !preview_sees(tx.previewer.as_ref(), subject)? {
            continue;
        }
        for (_, writer) in schema.derived_for_table(subject.table()) {
            if !writer.keyed() {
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
            names.cohort.cancel(key);
            links::clear(tx, writer, subject)?;
            let held = slots(tx, key, &mut names.settled)?;
            if held.is_empty() && !names.pools.is_empty() {
                cancelled.insert(key);
            }
            for (local, child) in held {
                names.depart(tx, key, local, child)?;
                names.erasing.remove(&child);
                names.unclaimed.insert(child, erase(tx, child)?);
                deleted.push(child);
            }
            names.cancel_loans(key)?;
        }
    }
    // A delayed root can be the entire set. No slot then called depart,
    // and erasure may already have removed the subject's owner edge.
    if !cancelled.is_empty() {
        for (&(output, _), pool) in &mut names.pools {
            pool.plans.retain(|&subject, _| {
                if cancelled.contains(&ownership(subject, output)) {
                    pool.ranks.remove(&subject);
                    return false;
                }
                true
            });
        }
    }
    Ok(())
}

/// Erases the rows the wave left unclaimed, and the rows they emitted.
pub(super) fn erase_unclaimed(tx: &mut Tx, names: &mut Pending) -> Result<(), Error> {
    names.return_loans(tx)?;
    let mut erased = Vec::new();
    for child in std::mem::take(&mut names.erasing) {
        names.visits += 1;
        if let Some(stood) = names.unclaimed.get_mut(&child) {
            *stood = erase(tx, child)?;
            erased.push(child);
        }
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
    fields: &crate::schema::Fields,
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
        for (key, before) in tx.rows.entity_rows(child, old)? {
            if key.aspect() != PRESENCE {
                let pair = (Some(&before), None);
                sync_isolated_refs(&tx.schema, &mut tx.rows, child, key.aspect(), pair)?;
            }
            tx.rows.delete(key)?;
        }
    }
    Ok(())
}

pub(super) use witnessed::claims;
