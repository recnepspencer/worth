//! The native graph laws a relation opts into, checked against the
//! candidate at the end of every batch stage. Each check reads through the
//! draft, so whatever it relied on is in the read set and re-proved at the
//! writer fence.

use std::collections::BTreeSet;

use worth_id::EntityId;

use crate::rows::{in_range, locate, out_range, require, sources, Draft, Edge};
use crate::schema::{RelationDecl, Schema};
use crate::walks::draft_reaches;
use worth_value::GraphBreach;

use crate::Error;

fn refuse(law: GraphBreach, entity: EntityId) -> Error {
    Error::Law { law, entity }
}

/// The laws an added edge must satisfy.
pub(super) fn check_added_edge(
    schema: &Schema,
    draft: &mut Draft,
    edge: Edge,
) -> Result<(), Error> {
    let decl = schema.relation(edge.kind)?;
    for (entity, table) in [(edge.from, decl.from()), (edge.to, decl.to())] {
        if entity.table() != table {
            return Err(Error::WrongTable {
                expected: table,
                found: entity.table(),
            });
        }
    }
    check_placement(schema, draft, edge)?;
    check_cardinality(decl, draft, edge)?;
    if decl.symmetric() && !draft.contains(&crate::rows::out_key(edge.to, edge.kind, edge.from))? {
        return Err(refuse(GraphBreach::Symmetry, edge.to));
    }
    check_acyclic(decl, draft, edge)
}

/// Refuses a cycle an added edge closes along the relations in `folded`.
/// Settling a fold needs its relation in order, so this runs before
/// settlement does.
pub(crate) fn check_folded_edges(
    schema: &Schema,
    draft: &mut Draft,
    folded: &BTreeSet<u32>,
) -> Result<(), Error> {
    for change in draft.changes()?.iter() {
        if change.before.is_none()
            && change.after.is_some()
            && let Some(edge) = Edge::from_out_row(&change.key)
            && folded.contains(&edge.kind)
        {
            check_acyclic(schema.relation(edge.kind)?, draft, edge)?;
        }
    }
    Ok(())
}

fn check_acyclic(decl: &RelationDecl, draft: &mut Draft, edge: Edge) -> Result<(), Error> {
    // A self edge is a cycle of one edge.
    if decl.acyclic()
        && (edge.from == edge.to || draft_reaches(draft, edge.kind, (edge.to, edge.from))?)
    {
        return Err(refuse(GraphBreach::Acyclicity, edge.from));
    }
    Ok(())
}

/// Directory edits can invalidate an unchanged edge at either end.
pub(super) fn check_placement(schema: &Schema, draft: &mut Draft, edge: Edge) -> Result<(), Error> {
    let decl = schema.relation(edge.kind)?;
    let from = require(draft, edge.from)?;
    let to = require(draft, edge.to)?;
    if edge.from == edge.to && !decl.self_edges() {
        return Err(refuse(GraphBreach::SelfEdge, edge.from));
    }
    if from.scope != to.scope && !decl.cross_context() {
        return Err(refuse(GraphBreach::CrossContext, edge.from));
    }
    if decl.same_partition() && from.cluster != to.cluster {
        return Err(refuse(GraphBreach::SamePartition, edge.from));
    }
    Ok(())
}

fn check_cardinality(decl: &RelationDecl, draft: &mut Draft, edge: Edge) -> Result<(), Error> {
    if let Some(limit) = decl.max_out()
        && draft.count(&out_range(edge.from, edge.kind))? > limit
    {
        return Err(refuse(GraphBreach::Cardinality, edge.from));
    }
    if let Some(limit) = decl.max_in()
        && draft.count(&in_range(edge.to, edge.kind))? > limit
    {
        return Err(refuse(GraphBreach::Cardinality, edge.to));
    }
    Ok(())
}

/// A removed edge of a symmetric relation must take its reverse along.
pub(super) fn check_removed_edge(
    schema: &Schema,
    draft: &mut Draft,
    edge: Edge,
) -> Result<(), Error> {
    let decl = schema.relation(edge.kind)?;
    if decl.symmetric() && draft.contains(&crate::rows::out_key(edge.to, edge.kind, edge.from))? {
        return Err(refuse(GraphBreach::Symmetry, edge.to));
    }
    Ok(())
}

/// Min reachability: a live `entity` of a relation's target table must be
/// reachable, backwards along the relation, from a live entity of its root
/// table, and keep the relation's minimum number of incoming edges.
pub(super) fn check_reachability(
    schema: &Schema,
    draft: &mut Draft,
    entity: EntityId,
) -> Result<(), Error> {
    for decl in schema.relations() {
        if let Some(minimum) = decl.min_in()
            && decl.to() == entity.table()
            && locate(draft, entity)?.is_some()
            && worth_id::usize_to_u64(sources(draft, entity, decl.kind())?.len()) < minimum
        {
            return Err(refuse(GraphBreach::MinReachability, entity));
        }
        let Some(root) = decl.reach_from() else {
            continue;
        };
        if decl.to() != entity.table() || entity.table() == root || locate(draft, entity)?.is_none()
        {
            continue;
        }
        // A relation's ends are of fixed tables, so a root is only ever
        // one edge back: a live source, when the relation leaves the root
        // table. Further back is the target table again, never the root.
        let mut rooted = false;
        if decl.from() == root {
            for source in sources(draft, entity, decl.kind())? {
                if locate(draft, source)?.is_some() {
                    rooted = true;
                    break;
                }
            }
        }
        if !rooted {
            return Err(refuse(GraphBreach::MinReachability, entity));
        }
    }
    Ok(())
}
