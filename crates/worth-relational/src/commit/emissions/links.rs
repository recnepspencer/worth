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

fn endpoint(table: TableId, end: &EmittedEndpoint, current: &Owned) -> Result<EntityId, Error> {
    match end {
        EmittedEndpoint::Live(id) if id.table() == table => Ok(*id),
        EmittedEndpoint::Local(k) => current
            .get(&(table.get(), k.clone()))
            .copied()
            .ok_or(Error::Schema("missing local endpoint")),
        EmittedEndpoint::Live(_) => Err(Error::Schema("wrong live endpoint table")),
    }
}

pub(super) fn replace(
    tx: &mut Tx,
    decl: &DerivedDecl,
    subject: EntityId,
    current: &Owned,
    rows: &Emissions,
) -> Result<(), Error> {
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
        for (_, (left, right)) in rows
            .links
            .as_deref()
            .into_iter()
            .flatten()
            .filter(|(k, _)| *k == kind)
        {
            let from = endpoint(a, left, current)?;
            let to = endpoint(b, right, current)?;
            if !anchors.contains(&if out { from } else { to })
                || (symmetric && !anchors.contains(&to))
            {
                return Err(Error::Schema("foreign emitted link anchor"));
            }
            require(&mut tx.rows, from)?;
            require(&mut tx.rows, to)?;
            if let Some((aspect, _)) = linked {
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
    for edge in prior.difference(&wanted) {
        tx.drop_edge(*edge)?;
    }
    for edge in wanted.difference(&prior) {
        edge.put(&mut tx.rows)?;
    }
    Ok(())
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
