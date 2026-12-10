//! The native graph laws a relation opts into, checked against the
//! candidate at the end of every batch stage. Each check reads through the
//! draft, so whatever it relied on is in the read set and re-proved at the
//! writer fence.

use std::collections::BTreeSet;

use worth_id::EntityId;

use crate::indexes::component_of;
use crate::rows::{in_range, locate, out_range, require, sources, targets, Draft, Edge};
use crate::schema::{RelationDecl, Schema};
use worth_value::GraphBreach;

use crate::Error;

fn refuse(law: GraphBreach, entity: EntityId) -> Error {
    Error::Law { law, entity }
}

/// The laws an added edge must satisfy.
pub(crate) fn check_added_edge(
    schema: &Schema,
    draft: &mut Draft,
    edge: Edge,
) -> Result<(), Error> {
    let decl = schema.relation(edge.kind)?;
    for (entity, table) in [(edge.from, decl.from), (edge.to, decl.to)] {
        if entity.table() != table {
            return Err(Error::WrongTable {
                expected: table,
                found: entity.table(),
            });
        }
    }
    let from = require(draft, edge.from)?;
    let to = require(draft, edge.to)?;
    if edge.from == edge.to && !decl.self_edges {
        return Err(refuse(GraphBreach::SelfEdge, edge.from));
    }
    if from.scope != to.scope && !decl.cross_context {
        return Err(refuse(GraphBreach::CrossContext, edge.from));
    }
    if decl.same_partition && from.cluster != to.cluster {
        return Err(refuse(GraphBreach::SamePartition, edge.from));
    }
    check_cardinality(decl, draft, edge)?;
    if decl.symmetric && !draft.contains(&crate::rows::out_key(edge.to, edge.kind, edge.from))? {
        return Err(refuse(GraphBreach::Symmetry, edge.to));
    }
    if decl.acyclic && edge.from != edge.to && reaches(draft, edge.kind, edge.to, edge.from)? {
        return Err(refuse(GraphBreach::Acyclicity, edge.from));
    }
    if let Some(limit) = decl.orbit_limit {
        let kind = edge.kind;
        let orbit = component_of(edge.from, limit, |entity, next| {
            next.extend(targets(draft, entity, kind)?);
            next.extend(sources(draft, entity, kind)?);
            Ok(())
        })?;
        if orbit.is_none() {
            return Err(refuse(GraphBreach::Orbit, edge.from));
        }
    }
    Ok(())
}

fn check_cardinality(decl: &RelationDecl, draft: &mut Draft, edge: Edge) -> Result<(), Error> {
    if let Some(limit) = decl.max_out
        && draft.count(&out_range(edge.from, edge.kind))? > limit
    {
        return Err(refuse(GraphBreach::Cardinality, edge.from));
    }
    if let Some(limit) = decl.max_in
        && draft.count(&in_range(edge.to, edge.kind))? > limit
    {
        return Err(refuse(GraphBreach::Cardinality, edge.to));
    }
    Ok(())
}

/// A removed edge of a symmetric relation must take its reverse along.
pub(crate) fn check_removed_edge(
    schema: &Schema,
    draft: &mut Draft,
    edge: Edge,
) -> Result<(), Error> {
    let decl = schema.relation(edge.kind)?;
    if decl.symmetric && draft.contains(&crate::rows::out_key(edge.to, edge.kind, edge.from))? {
        return Err(refuse(GraphBreach::Symmetry, edge.to));
    }
    Ok(())
}

/// Whether `to` can be reached from `from` along `kind` edges.
fn reaches(draft: &mut Draft, kind: u32, from: EntityId, to: EntityId) -> Result<bool, Error> {
    let mut seen = BTreeSet::from([from]);
    let mut todo = vec![from];
    while let Some(entity) = todo.pop() {
        for next in targets(draft, entity, kind)? {
            if next == to {
                return Ok(true);
            }
            if seen.insert(next) {
                todo.push(next);
            }
        }
    }
    Ok(false)
}

/// Min reachability: a live `entity` of a relation's target table must be
/// reachable, backwards along the relation, from an entity of its root
/// table, and keep the relation's minimum number of incoming edges.
pub(crate) fn check_reachability(
    schema: &Schema,
    draft: &mut Draft,
    entity: EntityId,
) -> Result<(), Error> {
    for decl in schema.relations() {
        if let Some(minimum) = decl.min_in
            && decl.to == entity.table()
            && locate(draft, entity)?.is_some()
            && worth_id::usize_to_u64(sources(draft, entity, decl.kind)?.len()) < minimum
        {
            return Err(refuse(GraphBreach::MinReachability, entity));
        }
        let Some(root) = decl.reach_from else {
            continue;
        };
        if decl.to != entity.table()
            || entity.table() == root
            || crate::rows::locate(draft, entity)?.is_none()
        {
            continue;
        }
        let mut seen = BTreeSet::from([entity]);
        let mut todo = vec![entity];
        let mut rooted = false;
        while let Some(at) = todo.pop() {
            for source in sources(draft, at, decl.kind)? {
                if source.table() == root && crate::rows::locate(draft, source)?.is_some() {
                    rooted = true;
                    break;
                }
                if seen.insert(source) {
                    todo.push(source);
                }
            }
            if rooted {
                break;
            }
        }
        if !rooted {
            return Err(refuse(GraphBreach::MinReachability, entity));
        }
    }
    Ok(())
}
