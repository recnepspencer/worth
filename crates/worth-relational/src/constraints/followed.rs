//! The relations a scoped invariant follows. A rule over rows of `E` that
//! follows `R` reads, from each row of its scope, the neighbours one hop
//! along `R`; so its verdict on a row moves when the row changes, when an
//! edge of `R` at the row is added or removed, and when a neighbour
//! changes. This module turns the rows and edges a stage touched into the
//! subjects that must be decided again, and reads each subject's
//! neighbours, every read through the tracked draft so the writer fence
//! re-proves the graph a rule relied on before it rebases the commit.

use std::collections::BTreeSet;

use worth_id::{EntityId, SchemaAspectId};

use crate::rows::{aspect_key, in_range, locate, out_range, Draft, Edge};
use crate::schema::{InvariantDecl, InvariantFollow, ScopedRow, WalkDirection};
use crate::Error;

/// What one stage changed: the entities whose own rows moved (created,
/// edited, moved or deleted) and the edges it added or removed.
pub(super) struct Touched<'a> {
    pub(super) rows: &'a BTreeSet<EntityId>,
    pub(super) edges: &'a [Edge],
}

/// Adds to `subjects` every row of `invariant`'s table whose followed
/// neighbourhood `touched` moved: the endpoint an added or removed edge
/// hangs from, and every row a changed neighbour is reached from, over
/// the graph both before and after the stage. Rows and edges of tables
/// and relations the invariant does not follow cost one comparison each.
pub(super) fn reach(
    invariant: &InvariantDecl,
    draft: &mut Draft,
    touched: &Touched<'_>,
    subjects: &mut BTreeSet<EntityId>,
) -> Result<(), Error> {
    for follow in &invariant.follows {
        for edge in touched.edges.iter().filter(|e| e.kind == follow.relation) {
            let subject = match follow.direction {
                WalkDirection::In => edge.to,
                WalkDirection::Out | WalkDirection::Both => edge.from,
            };
            if subject.table() == invariant.table {
                subjects.insert(subject);
            }
        }
        for neighbor in touched.rows.iter().filter(|e| e.table() == follow.table) {
            let back = back_range(follow, *neighbor);
            let mut found = Vec::new();
            // The graph the stage began on: an edge it removed still names
            // the row the neighbour was reached from. The removal is itself
            // a write the fence re-proves, so this read records nothing.
            draft.base().scan(&back, |key, _| found.push(key.item()))?;
            // The graph the stage leaves, tracked: an edge a concurrent
            // commit adds at the neighbour refuses this one to run again.
            draft.scan(&back, |key, _| found.push(key.item()))?;
            subjects.extend(found.into_iter().filter(|e| e.table() == invariant.table));
        }
    }
    Ok(())
}

/// The edges a neighbour is reached over, seen from the neighbour: the
/// sources of its incoming edges for a rule following out to it, the
/// targets of its outgoing edges for a rule following in from it.
fn back_range(
    follow: &InvariantFollow,
    neighbor: EntityId,
) -> std::ops::RangeInclusive<crate::rows::RowKey> {
    match follow.direction {
        WalkDirection::In => out_range(neighbor, follow.relation),
        WalkDirection::Out | WalkDirection::Both => in_range(neighbor, follow.relation),
    }
}

/// `entity` as a check reads it, with the aspects in `reads`, or `None`
/// when it does not stand on the candidate. Every read is tracked.
pub(super) fn read_row(
    draft: &mut Draft,
    entity: EntityId,
    reads: &[SchemaAspectId],
) -> Result<Option<ScopedRow>, Error> {
    let Some(placement) = locate(draft, entity)? else {
        return Ok(None);
    };
    let mut aspects = Vec::with_capacity(reads.len());
    for aspect in reads {
        let key = aspect_key(placement, entity, *aspect);
        aspects.push(draft.get(&key)?.map(|cell| cell.to_vec()));
    }
    Ok(Some(ScopedRow {
        entity,
        scope: placement.scope,
        aspects,
        neighbors: Vec::new(),
    }))
}

/// The neighbours of `entity` along each of `follows`, in
/// declaration order and id order within each, one hop only: a neighbour
/// follows nothing, so a cycle or a self-loop reads each row at most once
/// per follow. An edge to a row no longer standing contributes nothing.
pub(super) fn neighbors(
    follows: &[InvariantFollow],
    draft: &mut Draft,
    entity: EntityId,
) -> Result<Vec<Vec<ScopedRow>>, Error> {
    let mut all = Vec::with_capacity(follows.len());
    for follow in follows {
        let range = match follow.direction {
            WalkDirection::In => in_range(entity, follow.relation),
            WalkDirection::Out | WalkDirection::Both => out_range(entity, follow.relation),
        };
        let mut reached = Vec::new();
        draft.scan(&range, |key, _| reached.push(key.item()))?;
        let mut rows = Vec::with_capacity(reached.len());
        for neighbor in reached.into_iter().filter(|e| e.table() == follow.table) {
            rows.extend(read_row(draft, neighbor, &follow.reads)?);
        }
        all.push(rows);
    }
    Ok(all)
}
