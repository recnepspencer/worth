//! Identified edges follow their rows. An identified relation's edge is
//! the row holding it in the relation's endpoints aspect, one two-field
//! three-way cell `[from, to]`, so two concurrent rewires of one edge
//! conflict. Whatever wrote the row (an action, a merge, a restore), its
//! half edges are settled here as the commit seals: each half names the
//! row, a half naming a row that no longer holds it goes, and a second row
//! holding one pair of endpoints is refused. One owner for the pair, so a
//! merge can never leave a row and its edge apart. An action's own writes
//! settle sooner too, before it next reads the graph (a delete, a target
//! read, a stage's laws), so it never acts on an edge its rows no longer
//! hold nor misses one they now do.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use super::tx::Tx;
use crate::lifecycle::EdgeLaw;
use crate::rows::{
    aspect_key, cell, directory_key, locate, named, DirectoryRow, Draft, Edge, RowSpace, Scope,
    StoredCell, RESERVED_CLUSTERS,
};
use crate::Error;

/// One identified row: its relation's kind and endpoints aspect.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Followed {
    kind: u32,
    aspect: SchemaAspectId,
    row: EntityId,
}

impl Tx {
    /// Notes a write to `aspect` of a row: an identified relation's
    /// endpoints leave their half edges to settle before the graph is read.
    pub(super) fn note_endpoints(&mut self, aspect: SchemaAspectId) {
        self.unfollowed |= self.schema.identified_by_aspect().contains_key(&aspect);
    }

    /// Settles the half edges of the identified rows this action wrote
    /// since they were last settled.
    pub(super) fn follow_written_edges(&mut self) -> Result<(), Error> {
        match self.unfollowed {
            true => follow_identified_edges(self),
            false => Ok(()),
        }
    }
}

/// Settles the half edges of every identified row the commit touched:
/// its endpoints written, or a half edge naming it written, when the
/// transaction's transition follows identified edges.
pub(super) fn follow_identified_edges(tx: &mut Tx) -> Result<(), Error> {
    match tx.transition.laws().identified_edges {
        EdgeLaw::Follow => {}
        EdgeLaw::Exempt => return Ok(()),
    }
    let aspects = tx.schema.identified_by_aspect();
    if aspects.is_empty() {
        return Ok(());
    }
    let mut touched: BTreeMap<Followed, BTreeSet<Edge>> = BTreeMap::new();
    for change in tx.rows.changes()?.iter() {
        let key = change.key;
        if key.scope() != Scope::Branch {
            continue;
        }
        if key.cluster() < RESERVED_CLUSTERS {
            if let Some(kind) = aspects.get(&key.aspect()) {
                let (kind, aspect, row) = (*kind, key.aspect(), key.entity());
                touched.entry(Followed { kind, aspect, row }).or_default();
            }
            continue;
        }
        let Some(edge) = Edge::from_out_row(&key) else {
            continue;
        };
        let Some(aspect) = tx
            .schema
            .relation(edge.kind)
            .ok()
            .and_then(|r| r.identified())
            .filter(|a| aspects.get(a) == Some(&edge.kind))
        else {
            continue;
        };
        let before = change.before.as_ref().map(|atom| atom.cell());
        for fields in [before, change.after.as_ref()].into_iter().flatten() {
            if let Some(row) = named(fields) {
                let followed = Followed {
                    kind: edge.kind,
                    aspect,
                    row,
                };
                touched.entry(followed).or_default().insert(edge);
            }
        }
    }
    let base = tx.rows.base().clone();
    let mut holds = Vec::with_capacity(touched.len());
    for (followed, mut edges) in touched {
        edges.extend(held(&base, followed)?);
        let now = holding(&mut tx.rows, followed)?;
        // Every edge naming the row but for the one it holds goes first,
        // so two rows swapping endpoints in one commit never collide.
        for edge in edges {
            if Some(edge) != now && edge.row(&mut tx.rows)? == Some(followed.row) {
                tx.drop_edge(edge)?;
            }
        }
        holds.extend(now.map(|edge| (edge, followed.row)));
    }
    for (edge, row) in holds {
        match edge.row(&mut tx.rows)? {
            Some(other) if other != row => {
                return Err(Error::IdentifiedEdge {
                    entity: row,
                    what: "a second row on one pair of endpoints",
                });
            }
            _ => edge.put_cell(&mut tx.rows, cell(vec![Value::Entity(row)]))?,
        }
    }
    tx.unfollowed = false;
    Ok(())
}

/// The edge `followed` holds on the draft: none once it is gone.
fn holding(rows: &mut Draft, followed: Followed) -> Result<Option<Edge>, Error> {
    let Some(placement) = locate(rows, followed.row)? else {
        return Ok(None);
    };
    let key = aspect_key(placement, followed.row, followed.aspect);
    Ok(rows
        .get(&key)?
        .and_then(|fields| edge(followed.kind, &fields)))
}

/// The edge `followed` held on the commit's base.
fn held(base: &RowSpace, followed: Followed) -> Result<Option<Edge>, Error> {
    let Some(directory) = base.get(&directory_key(followed.row))? else {
        return Ok(None);
    };
    let placement = DirectoryRow::decode(directory.cell())?;
    let key = aspect_key(placement, followed.row, followed.aspect);
    let fields = base.get(&key)?;
    Ok(fields.and_then(|atom| edge(followed.kind, atom.cell())))
}

/// The edge an endpoints cell `[from, to]` holds.
fn edge(kind: u32, fields: &StoredCell) -> Option<Edge> {
    match fields.inline()? {
        [Value::Entity(from), Value::Entity(to)] => Some(Edge {
            kind,
            from: *from,
            to: *to,
        }),
        _ => None,
    }
}

/// Resolve a changed payload through its row's endpoint aspect.
pub(super) fn row_edge(
    schema: &crate::Schema,
    rows: &mut Draft,
    row: EntityId,
) -> Result<Option<Edge>, Error> {
    for (&aspect, &kind) in schema.identified_by_aspect() {
        if schema.aspect(aspect)?.table() == row.table() {
            return holding(rows, Followed { kind, aspect, row });
        }
    }
    Ok(None)
}
