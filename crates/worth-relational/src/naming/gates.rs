//! Disclosure-scoped gates over lineage. A derived producer learns of a
//! name only through the gate of its subject's disclosure scope, the owner
//! entity its subject is disclosed with (or the subject itself outside
//! every class): the gate row `(scope, name)` stands exactly while every
//! entity holding the name, or that last held it, is disclosed in that one
//! scope. A name never born and one withheld from the subject read alike,
//! as a gate that does not stand, so nothing of a withheld name's lineage
//! or holders reaches the producer or wakes it. A standing gate names the
//! table of the entity holding the name, or that last held it, and only
//! that, so a producer confined to some tables refuses a name of another
//! before it reads the name's lineage. Whether a name lives is
//! kept apart from where it is disclosed: a visible ancestor lists its
//! successors, and a withheld successor's liveness is all the producer
//! learns of it.
//!
//! Every row here is a function of the branch's lineage records, the
//! owner edges of child-table entities and the program's classes. It is
//! refreshed wherever a record or an edge changes (before settlement and
//! inside each settlement stage, so every naming write and every owner
//! move a commit, merge, landing or import makes is covered). The branch's
//! stamp records the classes the gates were placed by. Whenever the stamp
//! names other classes, the gates are rebuilt over the whole branch before
//! a lineage row or an edge is refreshed, and before any producer runs, so
//! no producer reads a gate placed under classes not its program's. A
//! branch that has never held a name has neither gates nor stamp. The
//! rows fork, rewind, checkpoint and reopen with the branch, and a merge
//! never merges them: it refreshes them from what it merged.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, TableId};
use worth_schema::CoDisclosure;
use worth_value::{InlineBytes, PersistentNameId, Value};

use super::record::{is_lineage_row, NameState, Record};
use super::standing::lineage_record;
use super::NameHolder;
use crate::rows::{cell, key_entities, Draft, RowKey, RowSpace, Scope, StoredCell, SystemCluster};

mod placed;

use crate::schema::Schema;
use crate::Error;
use placed::Placed;

/// `(scope, name)`: while the name is disclosed in `scope`, its holder's
/// table, if an entity holds it.
const GATE: u32 = 0;
/// `name`: the scope its gate stands in and its child-table disclosers.
const PLACED: u32 = 1;
/// `name`: an empty row while the name is live.
const LIVE: u32 = 2;
/// A child-table entity: every name it discloses, in name order.
const DISCLOSES: u32 = 3;
/// The branch's one row: the classes its gates were placed under.
const STAMP: u32 = 4;
/// Unconsumed, retired sides of an emitted split, across the writer's pool.
const SUPPRESSED: u32 = 5;

fn side_key(owner: EntityId, origin: &super::SplitOrigin, side: &worth_schema::SplitKey) -> RowKey {
    let stamp = worth_id::derive(
        Domain::NameScope,
        &[
            &owner.to_le_bytes(),
            &origin.output.get().to_le_bytes(),
            origin.parent.as_bytes(),
            &side.scheme.to_le_bytes(),
            side.context.as_bytes(),
            side.column.as_bytes(),
        ],
    );
    keyed(SUPPRESSED, &[&stamp])
}

pub(crate) fn suppressed_sides(
    rows: &mut Draft,
    owner: EntityId,
    origin: &super::SplitOrigin,
    side: &worth_schema::SplitKey,
) -> Result<BTreeSet<PersistentNameId>, Error> {
    names_at(rows, side_key(owner, origin, side))
}

/// A row of the gate cluster, keyed by a digest of what it is about, so
/// no key names an entity: the rows are maintenance, which no write
/// admission charges to the actor whose commit moved them.
fn keyed(aspect: u32, parts: &[&[u8]]) -> RowKey {
    let digest = (parts.iter()).fold(
        Derivation::new(Domain::NameScope).u64(aspect.into()),
        |hash, part| hash.fixed(part),
    );
    let (high, low) = key_entities(digest.finish());
    RowKey::system(SystemCluster::NameScopes, high, SchemaAspectId::new(aspect)).with_item(low)
}

fn by_name(name: PersistentNameId, aspect: u32) -> RowKey {
    keyed(aspect, &[&name.to_bytes()])
}

fn discloses_key(entity: EntityId) -> RowKey {
    keyed(DISCLOSES, &[&entity.to_le_bytes()])
}

/// The gate of `name` in disclosure scope `scope`.
pub(crate) fn gate_key(scope: EntityId, name: PersistentNameId) -> RowKey {
    keyed(GATE, &[&scope.to_le_bytes(), &name.to_bytes()])
}

/// The gate row of `record`: its holder's table, or none.
fn gate_cell(record: &Record) -> StoredCell {
    let NameHolder::Entity(entity) = record.state.holder() else {
        return cell(Vec::new());
    };
    cell(vec![Value::UInt(entity.table().get().into())])
}

/// The holder table a standing gate names, if an entity holds its name.
pub(crate) fn gate_table(gate: &StoredCell) -> Result<Option<TableId>, Error> {
    let corrupt = || Error::Corrupt("name scope row");
    match gate.fields()? {
        [] => Ok(None),
        [Value::UInt(table)] => Ok(Some(TableId::new(
            (*table).try_into().map_err(|_| corrupt())?,
        ))),
        _ => Err(corrupt()),
    }
}

/// The row that stands while `name` is live.
pub(crate) fn live_key(name: PersistentNameId) -> RowKey {
    by_name(name, LIVE)
}

/// The stamp of `classes`: a digest of what a scope depends on, each
/// child table and the owner edge it is disclosed through.
fn stamp(classes: &CoDisclosure) -> StoredCell {
    let digest = (classes.children()).fold(
        Derivation::new(Domain::NameScope).u64(STAMP.into()),
        |hash, (child, class)| hash.u64(child.get().into()).u64(class.via.into()),
    );
    cell(vec![Value::Bytes(InlineBytes::from_array(
        &digest.finish(),
    ))])
}

/// The name whose lineage record `key` holds.
fn lineage_name(key: &RowKey) -> PersistentNameId {
    let mut bytes = [0; 32];
    let (high, low) = bytes.split_at_mut(EntityId::WIRE_BYTES);
    high.copy_from_slice(&key.entity().to_le_bytes());
    low.copy_from_slice(&key.item().to_le_bytes());
    PersistentNameId::from_bytes(bytes)
}

fn names_cell(names: &BTreeSet<PersistentNameId>) -> StoredCell {
    cell(names.iter().map(|name| Value::name(*name)).collect())
}

fn decode_names(cell: &StoredCell) -> Result<BTreeSet<PersistentNameId>, Error> {
    (cell.fields()?.iter())
        .map(|value| {
            let Value::Name(name) = value else {
                return Err(Error::Corrupt("disclosed names row"));
            };
            Ok(**name)
        })
        .collect()
}

fn disclosed_by(rows: &mut Draft, entity: EntityId) -> Result<BTreeSet<PersistentNameId>, Error> {
    names_at(rows, discloses_key(entity))
}

fn names_at(rows: &mut Draft, key: RowKey) -> Result<BTreeSet<PersistentNameId>, Error> {
    match rows.get(&key)? {
        Some(cell) => decode_names(&cell),
        None => Ok(BTreeSet::new()),
    }
}

fn put_or_clear(rows: &mut Draft, key: RowKey, cell: Option<StoredCell>) -> Result<(), Error> {
    match (rows.get(&key)?, cell) {
        (now, Some(cell)) if now.as_ref() != Some(&cell) => rows.put(key, cell),
        (Some(_), None) => rows.delete(key),
        _ => Ok(()),
    }
}

/// Refreshes the gates of every name the rows at `keys` can move: each
/// name whose lineage record one of them is, and each name a child-table
/// entity discloses whose owner edge one of them is. A gate is written
/// only when it starts or stops standing, so its readers wake exactly
/// then. Rows that are neither lineage nor edges move no gate and are not
/// read; any lineage row or edge first has the gates checked against the
/// program's classes, since an edge that is no owner edge now may have
/// been one under the classes the gates were placed by.
pub(crate) fn refresh_gates<'k>(
    schema: &Schema,
    rows: &mut Draft,
    keys: impl IntoIterator<Item = &'k RowKey> + Clone,
) -> Result<(), Error> {
    let moves = |key: &RowKey| {
        is_lineage_row(key)
            || (key.scope() == Scope::Branch && key.cluster() == SystemCluster::RelationOut.id())
    };
    if !keys.clone().into_iter().any(moves) || verify_gates(schema, rows)? {
        return Ok(());
    }
    let classes = schema.classes();
    let mut names = BTreeSet::new();
    let mut moved = BTreeSet::new();
    for key in keys {
        if is_lineage_row(key) {
            names.insert(lineage_name(key));
        } else if key.scope() == Scope::Branch
            && key.cluster() == SystemCluster::RelationOut.id()
            && classes
                .child(key.entity().table())
                .is_some_and(|child| child.via == key.aspect().get())
        {
            moved.insert(key.entity());
        }
    }
    for entity in moved {
        names.extend(disclosed_by(rows, entity)?);
    }
    for name in names {
        refresh(classes, rows, name)?;
    }
    Ok(())
}

fn refresh(classes: &CoDisclosure, rows: &mut Draft, name: PersistentNameId) -> Result<(), Error> {
    let record = lineage_record(rows, name)?;
    let now = match &record {
        Some(record) => Placed::of(classes, rows, record)?,
        None => Placed::default(),
    };
    let placed = by_name(name, PLACED);
    let was = match rows.get(&placed)? {
        Some(cell) => Placed::decode(&cell)?,
        None => Placed::default(),
    };
    let live = record.as_ref().is_some_and(|record| record.state.is_live());
    put_or_clear(rows, live_key(name), live.then(|| cell(Vec::new())))?;
    if let Some(scope) = was.scope.filter(|&scope| now.scope != Some(scope)) {
        rows.delete(gate_key(scope, name))?;
    }
    if let Some(scope) = now.scope {
        put_or_clear(rows, gate_key(scope, name), record.as_ref().map(gate_cell))?;
    }
    if was == now {
        return Ok(());
    }
    let (before, after) = (
        BTreeSet::from_iter(&was.children),
        BTreeSet::from_iter(&now.children),
    );
    let moved = before
        .symmetric_difference(&after)
        .map(|&&entity| (discloses_key(entity), after.contains(&entity)));
    let sides = was
        .side
        .into_iter()
        .chain(now.side)
        .filter(|_| was.side != now.side)
        .map(|key| (key, Some(key) == now.side));
    for (key, add) in moved.chain(sides) {
        let mut names = names_at(rows, key)?;
        match add {
            true => names.insert(name),
            false => names.remove(&name),
        };
        let row = (!names.is_empty()).then(|| names_cell(&names));
        put_or_clear(rows, key, row)?;
    }
    put_or_clear(rows, placed, (now != Placed::default()).then(|| now.cell()))
}

/// Checks the gates against the classes the branch's stamp records, and
/// rebuilds them under the program's when those differ, before a producer
/// reads one; answers whether it rebuilt. A branch that has never held a
/// name has no gate to place, whatever its classes.
pub(crate) fn verify_gates(schema: &Schema, rows: &mut Draft) -> Result<bool, Error> {
    let stamped = rows.get(&keyed(STAMP, &[]))?;
    if stamped == Some(stamp(schema.classes())) {
        return Ok(false);
    }
    let names = RowKey::cluster_range(Scope::Branch, SystemCluster::Names.id());
    if stamped.is_none() && rows.count(&names)? == 0 {
        return Ok(false);
    }
    rebuild_gates(schema, rows)?;
    Ok(true)
}

/// The rows `rows` with their gates rebuilt under the program's classes,
/// or none when they already stand under them: what a private evaluation
/// of a retained or reconstructed snapshot reads, so a commit made under
/// other classes never shows a producer a gate its program would not place.
pub(crate) fn gated(schema: &Schema, rows: &RowSpace) -> Result<Option<RowSpace>, Error> {
    let mut draft = Draft::new(rows.clone());
    if !verify_gates(schema, &mut draft)? {
        return Ok(None);
    }
    let mut gated = rows.clone();
    if let Some(newest) = rows.tree().summary().max_stamp() {
        gated.apply(&draft.changes()?, newest)?;
    }
    Ok(Some(gated))
}

/// Rebuilds every gate of the branch from its lineage records under the
/// program's classes and stamps them, writing only the rows that differ,
/// so a program whose classes changed reads each name where its classes
/// disclose it.
fn rebuild_gates(schema: &Schema, rows: &mut Draft) -> Result<(), Error> {
    let classes = schema.classes();
    let mut records = Vec::new();
    let lineage = RowKey::cluster_range(Scope::Branch, SystemCluster::Names.id());
    let mut corrupt = None;
    rows.scan(&lineage, |_, cell| match Record::decode(cell) {
        Ok(record) => records.push(record),
        Err(error) => corrupt = corrupt.take().or(Some(error)),
    })?;
    if let Some(error) = corrupt {
        return Err(error);
    }
    let mut wanted = BTreeMap::from([(keyed(STAMP, &[]), stamp(classes))]);
    let mut discloses: BTreeMap<RowKey, BTreeSet<PersistentNameId>> = BTreeMap::new();
    for record in &records {
        let placed = Placed::of(classes, rows, record)?;
        if let NameState::Live { .. } = record.state {
            wanted.insert(live_key(record.name), cell(Vec::new()));
        }
        if let Some(scope) = placed.scope {
            wanted.insert(gate_key(scope, record.name), gate_cell(record));
        }
        for key in placed
            .children
            .iter()
            .copied()
            .map(discloses_key)
            .chain(placed.side)
        {
            discloses.entry(key).or_default().insert(record.name);
        }
        if placed != Placed::default() {
            wanted.insert(by_name(record.name, PLACED), placed.cell());
        }
    }
    for (key, names) in &discloses {
        wanted.insert(*key, names_cell(names));
    }
    let mut held = Vec::new();
    let all = RowKey::cluster_range(Scope::Branch, SystemCluster::NameScopes.id());
    rows.scan(&all, |key, _| held.push(*key))?;
    for key in held.into_iter().filter(|key| !wanted.contains_key(key)) {
        rows.delete(key)?;
    }
    for (key, cell) in wanted {
        put_or_clear(rows, key, Some(cell))?;
    }
    Ok(())
}

/// Whether `cell` is a well-formed row at `key` of the gate cluster.
pub fn validate_name_scope(key: &RowKey, cell: &StoredCell) -> Result<(), Error> {
    match key.aspect().get() {
        GATE => gate_table(cell).map(drop),
        LIVE if cell.fields()?.is_empty() => Ok(()),
        PLACED => Placed::decode(cell).map(drop),
        DISCLOSES | SUPPRESSED if !decode_names(cell)?.is_empty() => Ok(()),
        STAMP if matches!(cell.fields()?, [Value::Bytes(digest)] if digest.len() == 32) => Ok(()),
        _ => Err(Error::Corrupt("name scope row")),
    }
}
