//! Each relation has one writer and one anchoring side. Diff just that
//! subject's adjacency ranges. Both halves go through the native edge door.
use super::{DerivedDecl, Emissions, Error, Owned, Tx};
use crate::rows::{
    incident, require, sources, targets, Draft, Edge, RowChange, RowSpace, SystemCluster, PRESENCE,
};
use crate::rows::{ownership, OwnershipRow, RowKey, NO_ITEM};
use crate::schema::EmittedEndpoint;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, TableId};
use worth_value::InlineBytes;

type Associations = BTreeMap<RowKey, BTreeMap<(u32, EntityId), InlineBytes>>;

pub(super) fn disclose(tx: &mut Tx, child: EntityId, owner: EntityId) -> Result<(), Error> {
    let Some(class) = tx.schema.classes().child(child.table()) else {
        return Ok(());
    };
    if owner.table() != class.owner {
        return Err(Error::Schema("wrong emitted owner"));
    }
    let kind = class.via;
    match targets(&mut tx.rows, child, kind)?.as_slice() {
        [] => Edge {
            kind,
            from: child,
            to: owner,
        }
        .put(&mut tx.rows),
        [held] if *held == owner => Ok(()),
        _ => Err(Error::Schema("an emitted row changed disclosure owner")),
    }
}

pub(super) struct Diff {
    associations: Associations,
    prior: BTreeSet<Edge>,
    wanted: BTreeSet<Edge>,
    fields: Vec<(EntityId, worth_id::SchemaAspectId, EntityId)>,
    pub(super) missing: Vec<(TableId, &'static str, TableId)>,
}

pub(super) fn clear(tx: &mut Tx, decl: &DerivedDecl, subject: EntityId) -> Result<(), Error> {
    resolve(
        (&tx.schema, &mut tx.rows),
        decl,
        subject,
        &Owned::new(),
        &Emissions::default(),
        &mut |_, _, _| Ok(None),
    )?
    .apply(tx, None)
}

pub(super) fn pairs(
    rows: &Emissions,
    kind: u32,
    a: TableId,
    linked: Option<(worth_id::SchemaAspectId, bool)>,
) -> impl Iterator<Item = (EmittedEndpoint, EmittedEndpoint)> + '_ {
    let unbound = rows
        .links
        .as_deref()
        .into_iter()
        .flatten()
        .filter(move |(k, _)| *k == kind)
        .map(|(_, pair)| pair.clone());
    let bound = rows
        .bound
        .iter()
        .filter(move |&(((table, _), aspect), _)| {
            *table == a.get() && linked.is_some_and(|(id, _)| id.get() == *aspect)
        })
        .map(|(((_, key), _), target)| (EmittedEndpoint::Local(key.clone()), target.clone()));
    unbound.chain(bound)
}

pub(super) fn resolve(
    (schema, draft): (&crate::Schema, &mut Draft),
    decl: &DerivedDecl,
    subject: EntityId,
    current: &Owned,
    rows: &Emissions,
    lookup: &mut impl FnMut(
        &mut Draft,
        TableId,
        &worth_value::InlineBytes,
    ) -> Result<Option<EntityId>, Error>,
) -> Result<Diff, Error> {
    let mut associations = Associations::new();
    let writer = ownership(subject, decl.output);
    let mut fields = Vec::new();
    let mut missing = Vec::new();
    let mut prior = BTreeSet::new();
    let mut wanted = BTreeSet::new();
    for &kind in &decl.links {
        let rel = schema.relation(kind)?;
        let linked = rel.linked_field();
        let (a, b, symmetric) = (rel.from(), rel.to(), rel.symmetric());
        let (anchor, out) = schema.link_anchor(rel, decl.output)?;
        let mut anchors = BTreeSet::new();
        if decl.emits.contains(&anchor) {
            anchors.extend(current.values().filter(|e| e.table() == anchor));
        } else if anchor == subject.table() && !symmetric {
            anchors.insert(subject);
        } else {
            return Err(Error::Schema(
                "an emitted link needs a local side or a subject anchor",
            ));
        }
        let anchor_key = |id| {
            if id == subject {
                writer
            } else {
                writer.with_item(id)
            }
        };
        for &id in &anchors {
            if linked.is_none() && decl.references() {
                associations.entry(anchor_key(id)).or_default();
            }
            if out {
                for to in targets(draft, id, kind)? {
                    prior.insert(Edge { kind, from: id, to });
                }
            } else {
                for from in sources(draft, id, kind)? {
                    prior.insert(Edge { kind, from, to: id });
                }
            }
        }
        for (left, right) in pairs(rows, kind, a, linked) {
            let mut endpoint = |table: TableId, end: EmittedEndpoint| match end {
                EmittedEndpoint::Live(id) if id.table() == table => Ok(Some(id)),
                EmittedEndpoint::Local(k) => current
                    .get(&(table.get(), k))
                    .copied()
                    .map(Some)
                    .ok_or(Error::Schema("missing local endpoint")),
                EmittedEndpoint::Keyed(key) => lookup(draft, table, &key),
                EmittedEndpoint::Live(_) => Err(Error::Schema("wrong live endpoint table")),
            };
            let requested = match (linked, if out { &right } else { &left }) {
                (None, EmittedEndpoint::Keyed(key)) => Some(key.clone()),
                _ => None,
            };
            let from = endpoint(a, left)?;
            let to = endpoint(b, right)?;
            let (Some(from), Some(to)) = (from, to) else {
                let field = *decl
                    .reference_fields
                    .get(&kind)
                    .ok_or(Error::Schema("missing reference field"))?;
                missing.push((anchor, field, if from.is_none() { a } else { b }));
                continue;
            };
            if !anchors.contains(&if out { from } else { to })
                || (symmetric && !anchors.contains(&to))
            {
                return Err(Error::Schema("foreign emitted link anchor"));
            }
            require(draft, from)?;
            require(draft, to)?;
            if let Some((aspect, _)) = linked {
                fields.push((from, aspect, to));
            }
            if let Some(key) = requested {
                let (id, other) = if out { (from, to) } else { (to, from) };
                associations
                    .entry(anchor_key(id))
                    .or_default()
                    .insert((kind, other), key);
            }
            let edge = Edge { kind, from, to };
            if !wanted.insert(edge) {
                return Err(Error::Schema("duplicate emitted edge"));
            }
            if symmetric {
                wanted.insert(Edge {
                    kind,
                    from: to,
                    to: from,
                });
            }
        }
    }
    Ok(Diff {
        associations,
        prior,
        wanted,
        fields,
        missing,
    })
}

impl Diff {
    pub(super) fn apply(self, tx: &mut Tx, work: Option<&worth_exec::Work>) -> Result<(), Error> {
        let Self {
            associations,
            prior,
            wanted,
            fields,
            ..
        } = self;
        let checkpoint = |i: usize| -> Result<(), Error> {
            if i.is_multiple_of(1024)
                && let Some(w) = work
            {
                w.checkpoint()?;
            }
            Ok(())
        };
        for (i, (at, keyed)) in associations.into_iter().enumerate() {
            checkpoint(i)?;
            let before = tx.rows.get(&at)?;
            if at.item() == NO_ITEM && keyed.is_empty() {
                if before.is_some() {
                    tx.rows.delete(at)?;
                }
                continue;
            }
            let mut slot = match before {
                Some(cell) => OwnershipRow::decode(&cell)?,
                None if at.item() == NO_ITEM => OwnershipRow {
                    key: worth_value::InlineBytes::from_array(&[]),
                    settled: None,
                    keyed: BTreeMap::new(),
                },
                None => return Err(Error::Corrupt("missing reference anchor")),
            };
            if slot.keyed != keyed {
                slot.keyed = keyed;
                tx.rows.put(at, slot.cell())?;
            }
        }
        for (i, (from, aspect, to)) in fields.into_iter().enumerate() {
            checkpoint(i)?;
            let placement = require(&mut tx.rows, from)?;
            let key = crate::rows::aspect_key(placement, from, aspect);
            let after = crate::rows::cell(vec![worth_value::Value::Entity(to)]);
            let before = tx.rows.get(&key)?;
            if before.as_ref() != Some(&after) {
                crate::constraints::check_shape(&tx.schema, from, aspect, &after)?;
                crate::constraints::sync_isolated_refs(
                    &tx.schema,
                    &mut tx.rows,
                    from,
                    aspect,
                    (before.as_ref(), Some(&after)),
                )?;
                tx.rows.put(key, after)?;
            }
        }
        for (i, edge) in prior.iter().enumerate() {
            if crate::kernel::sweep_permits_unlink(!wanted.contains(edge), false) {
                checkpoint(i)?;
                tx.drop_edge(*edge)?;
            }
        }
        for (i, edge) in wanted.difference(&prior).enumerate() {
            checkpoint(i)?;
            edge.put(&mut tx.rows)?;
        }
        Ok(())
    }
}

/// The target can author a link on a row that the source meanwhile split
/// and reunited. The link follows its name to the one row that has it now.
/// Where no single row does, the relation's delete rule decides as usual.
pub(super) fn follow(tx: &mut Tx, row: EntityId) -> Result<(), Error> {
    let from = std::mem::take(&mut tx.imported);
    let heir = from.heir(tx, row);
    tx.imported = from;
    let Some(heir) = heir? else {
        return Ok(());
    };
    let moved = |id| if id == row { heir } else { id };
    for edge in incident(&mut tx.rows, row)? {
        let relation = tx.schema.relation(edge.kind)?;
        if tx.schema.emitted_link(edge.kind)
            || relation.linked_field().is_some()
            || relation.identified().is_some()
        {
            continue;
        }
        tx.drop_edge(edge)?;
        Edge {
            from: moved(edge.from),
            to: moved(edge.to),
            ..edge
        }
        .put(&mut tx.rows)?;
    }
    Ok(())
}

/// Cache just the opening slots of this dirty writer on each merge head.
/// A miss must not rescan all the other referrers of the missing key.
#[derive(Default)]
pub(super) struct Opening {
    slots: [Option<Owned>; 2],
}

impl Opening {
    pub(super) fn requested(
        &mut self,
        tx: &Tx,
        writer: RowKey,
        kind: u32,
        local: &EmittedEndpoint,
        (table, key): (TableId, &InlineBytes),
    ) -> Result<bool, Error> {
        let Some(source) = &tx.imported.source else {
            return Ok(false);
        };
        let rel = tx.schema.relation(kind)?;
        let (anchor_table, out) = tx.schema.link_anchor(rel, writer.aspect())?;
        let heads = [
            (tx.rows.base(), Some(writer.entity())),
            (source, tx.imported.origin(writer.entity())),
        ];
        for ((head, subject), cache) in heads.into_iter().zip(&mut self.slots) {
            let Some(subject) = subject else { continue };
            let Some(at) = head.placement(subject)? else {
                continue;
            };
            let mut prior = Draft::new(head.clone());
            let owner = match tx.schema.classes().child(subject.table()) {
                Some(class) => crate::constraints::owner_of(&mut prior, subject, class.via, at)?,
                None => subject,
            };
            let Some(holder) =
                crate::constraints::address_holder(&tx.schema, &mut prior, at, owner, table, key)?
            else {
                continue;
            };
            let slot = ownership(subject, writer.aspect());
            let (anchor, role) = match local {
                EmittedEndpoint::Local(k) => {
                    if cache.is_none() {
                        *cache = Some(super::owned_rows(
                            &mut prior,
                            slot,
                            &mut super::Settled::new(),
                        )?);
                    }
                    let Some(&id) = cache
                        .as_ref()
                        .and_then(|slots| slots.get(&(anchor_table.get(), k.clone())))
                    else {
                        continue;
                    };
                    (id, slot.with_item(id))
                }
                EmittedEndpoint::Live(id) if *id == writer.entity() => (subject, slot),
                EmittedEndpoint::Live(_) | EmittedEndpoint::Keyed(_) => continue,
            };
            let (from, to) = if out {
                (anchor, holder)
            } else {
                (holder, anchor)
            };
            let recorded = rel.linked_field().is_some()
                || prior
                    .get(&role)?
                    .as_ref()
                    .map(OwnershipRow::decode)
                    .transpose()?
                    .is_some_and(|row| row.keyed.get(&(kind, holder)) == Some(key));
            if crate::kernel::opening_match(
                crate::constraints::anchor_slot(&tx.schema, &mut prior, anchor, writer.aspect())?
                    == role,
                prior.contains(&crate::rows::out_key(from, kind, to))?,
                recorded,
            ) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Validate both insertions and removals. A forged pair of matching halves
/// must still be the answer to the persisted request, including the key
/// suffix of an unbound edge. Read only the writers touched by this delta.
pub(in crate::commit) fn check_replayed_requests(
    schema: &crate::Schema,
    rows: &RowSpace,
    changes: &[RowChange],
    head: &crate::derived::BranchDerived,
) -> Result<(), Error> {
    if !schema
        .derived()
        .iter()
        .any(|d| d.references() && !d.links.is_empty())
    {
        return Ok(());
    }
    let mut draft = Draft::new(rows.clone());
    let mut writers = BTreeSet::new();
    for change in changes {
        let key = change.key;
        if key.cluster() == SystemCluster::Emissions.id() && key.aspect() != PRESENCE {
            writers.insert(ownership(key.entity(), key.aspect()));
        } else if let Some(edge) = Edge::from_row(&key)
            && let Some(output) = schema.link_emitter(edge.kind)
        {
            let (_, out) = schema.link_anchor(schema.relation(edge.kind)?, output)?;
            let anchor = if out { edge.from } else { edge.to };
            if rows.placement(anchor)?.is_some() {
                let at = crate::constraints::anchor_slot(schema, &mut draft, anchor, output)?;
                writers.insert(ownership(at.entity(), output));
            }
        }
    }
    for writer in writers {
        let subject = writer.entity();
        let Some(at) = rows.placement(subject)? else {
            continue;
        };
        let (number, decl) = schema
            .producer(writer.aspect())
            .ok_or(Error::Corrupt("unknown replayed producer"))?;
        if !decl.references() || decl.links.is_empty() {
            continue;
        }
        let owner = match schema.classes().child(subject.table()) {
            Some(class) => crate::constraints::owner_of(&mut draft, subject, class.via, at)?,
            None => subject,
        };
        let current = super::owned_rows(&mut draft, writer, &mut super::Settled::new())?;
        let requests = head
            .emissions(crate::derived::Target::root(number, subject))?
            .unwrap_or_default();
        let diff = resolve(
            (schema, &mut draft),
            decl,
            subject,
            &current,
            &requests,
            &mut |draft, table, key| {
                crate::constraints::address_holder(schema, draft, at, owner, table, key)
            },
        )?;
        let mut exact = true;
        for (slot, keys) in diff.associations {
            let stored = draft
                .get(&slot)?
                .as_ref()
                .map(OwnershipRow::decode)
                .transpose()?;
            exact &= stored.map(|r| r.keyed).unwrap_or_default() == keys;
        }
        let mut mirrored = true;
        for edge in &diff.wanted {
            let [_, back] = edge.keys();
            mirrored &= draft.contains(&back)?;
        }
        if !crate::kernel::role_admitted(
            diff.missing.is_empty(),
            diff.prior == diff.wanted,
            mirrored,
            current.keys().eq(requests.rows.keys()),
            exact,
        ) {
            return Err(Error::Corrupt("replayed producer reference"));
        }
    }
    Ok(())
}
