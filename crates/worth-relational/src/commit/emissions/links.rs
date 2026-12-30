//! Each relation has one writer and one anchoring side. Diff just that
//! subject's adjacency ranges. Both halves go through the native edge door.
use super::{DerivedDecl, Emissions, Error, Owned, Tx};
use crate::rows::{incident, require, sources, targets, Edge};
use crate::schema::EmittedEndpoint;
use std::collections::BTreeSet;
use worth_id::{EntityId, TableId};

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
    prior: BTreeSet<Edge>,
    wanted: BTreeSet<Edge>,
    fields: Vec<(EntityId, worth_id::SchemaAspectId, EntityId)>,
    pub(super) missing: Vec<(TableId, &'static str, TableId)>,
}

pub(super) fn clear(tx: &mut Tx, decl: &DerivedDecl, subject: EntityId) -> Result<(), Error> {
    resolve(
        tx,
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
    tx: &mut Tx,
    decl: &DerivedDecl,
    subject: EntityId,
    current: &Owned,
    rows: &Emissions,
    lookup: &mut impl FnMut(
        &mut Tx,
        TableId,
        &worth_value::InlineBytes,
    ) -> Result<Option<EntityId>, Error>,
) -> Result<Diff, Error> {
    let mut fields = Vec::new();
    let mut missing = Vec::new();
    let mut prior = BTreeSet::new();
    let mut wanted = BTreeSet::new();
    for &kind in &decl.links {
        let rel = tx.schema.relation(kind)?;
        let linked = rel.linked_field();
        let (a, b, symmetric) = (rel.from(), rel.to(), rel.symmetric());
        let (anchor, out) = tx.schema.link_anchor(rel, decl.output)?;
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
        for &id in &anchors {
            if out {
                for to in targets(&mut tx.rows, id, kind)? {
                    prior.insert(Edge { kind, from: id, to });
                }
            } else {
                for from in sources(&mut tx.rows, id, kind)? {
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
                EmittedEndpoint::Keyed(key) => lookup(tx, table, &key),
                EmittedEndpoint::Live(_) => Err(Error::Schema("wrong live endpoint table")),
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
            require(&mut tx.rows, from)?;
            require(&mut tx.rows, to)?;
            if let Some((aspect, _)) = linked {
                fields.push((from, aspect, to));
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
        prior,
        wanted,
        fields,
        missing,
    })
}

impl Diff {
    pub(super) fn apply(self, tx: &mut Tx, work: Option<&worth_exec::Work>) -> Result<(), Error> {
        let Self {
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
        for (i, edge) in prior.difference(&wanted).enumerate() {
            checkpoint(i)?;
            tx.drop_edge(*edge)?;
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
        if tx.schema.emitted_link(edge.kind) || relation.identified().is_some() {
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
