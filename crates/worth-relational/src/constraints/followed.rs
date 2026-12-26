//! The paths a scoped invariant follows. A rule over rows of `E` that
//! follows a path reads, from each row of its scope, the rows the path's
//! hops compose to at its end; so its verdict on a row moves when the row
//! changes, when an edge of the path is added or removed at a hop the row
//! reaches, and when a row it reaches at the path's end changes. This
//! module turns the rows and edges a stage touched into the subjects that
//! must be decided again, walking each path back from what moved, and
//! reads each subject's reached rows walking it forward. Every walk is the
//! one bounded breadth-first walk (`walks::draft_path`) over the rows the
//! stage leaves, tracked, so the writer fence re-proves the graph a rule
//! relied on, at every hop, before it rebases the commit.

use std::collections::BTreeSet;

use worth_id::{EntityId, SchemaAspectId, TableId};

use crate::rows::{aspect_key, directory_key, locate, DirectoryRow, Draft, Edge};
use crate::schema::{
    EdgeDirection, InvariantDecl, InvariantFollow, RowBefore, ScopedRow, MAX_FOLLOW_NODES,
};
use crate::walks::{draft_path, PathMemo};
use crate::Error;

/// What one stage changed: the entities whose own rows moved (created,
/// edited, moved or deleted) and the edges it added or removed.
pub(super) struct Touched<'a> {
    pub(super) rows: &'a BTreeSet<EntityId>,
    pub(super) added: &'a [Edge],
    pub(super) removed: &'a [Edge],
}

/// A table's rows and the paths a check of them reads along.
#[derive(Clone, Copy)]
pub(super) struct Paths<'a> {
    pub(super) table: TableId,
    pub(super) follows: &'a [InvariantFollow],
    /// How a walk past its budget names the check.
    pub(super) name: &'static str,
}

impl InvariantDecl {
    pub(super) fn paths(&self) -> Paths<'_> {
        Paths {
            table: self.table,
            follows: &self.follows,
            name: self.name,
        }
    }
}

/// Adds to `subjects` every row of `paths`' table whose followed
/// neighbourhood `touched` moved: each row reaching, along the path's
/// first hops, the row an added or removed edge of a later hop hangs
/// from, and each row reaching a changed row at the path's end. Rows and
/// edges of tables and relations no path takes cost one comparison each.
pub(super) fn reach(
    paths: Paths<'_>,
    draft: &mut Draft,
    touched: &Touched<'_>,
    subjects: &mut BTreeSet<EntityId>,
) -> Result<(), Error> {
    for follow in paths.follows {
        let route = follow.route();
        for (at, hop) in follow.hops.iter().enumerate() {
            for edge in touched
                .added
                .iter()
                .chain(touched.removed)
                .filter(|e| e.kind == hop.relation)
            {
                let near = match hop.direction {
                    EdgeDirection::In => edge.to,
                    EdgeDirection::Out | EdgeDirection::Both => edge.from,
                };
                let before = route.get(..at).unwrap_or_default();
                back(paths.table, draft, (before, near), subjects)?;
            }
        }
        let end = follow.table();
        for row in touched.rows.iter().filter(|e| Some(e.table()) == end) {
            back(paths.table, draft, (&route, *row), subjects)?;
        }
    }
    Ok(())
}

/// Adds to `subjects` every row of `table` that reaches
/// `from` along `hops` over the graph the stage leaves, tracked: an edge a
/// concurrent commit adds anywhere along the way refuses this one to run
/// again. The graph the stage began on needs no walk: a row that reached
/// `from` only through an edge the stage removed is found from the
/// earliest such edge on its path, itself a touched edge whose hops back
/// to the row all still stand. The walk back is bounded by its hops only:
/// every row it finds must be decided again, so a row bound here would
/// refuse an edit to a widely reached row rather than bound a check,
/// which the walk forward does.
fn back(
    table: TableId,
    draft: &mut Draft,
    (hops, from): (&[(u32, EdgeDirection)], EntityId),
    subjects: &mut BTreeSet<EntityId>,
) -> Result<(), Error> {
    let reversed: Vec<(u32, EdgeDirection)> = (hops.iter().rev())
        .map(|(relation, direction)| (*relation, reverse(*direction)))
        .collect();
    let walked = draft_path(draft, &reversed, from, usize::MAX, None, None)?;
    let reached = (walked.steps().iter())
        .filter(|(distance, e)| *distance == hops.len() && e.table() == table)
        .map(|(_, e)| *e);
    subjects.extend(reached);
    Ok(())
}

fn reverse(direction: EdgeDirection) -> EdgeDirection {
    match direction {
        EdgeDirection::Out => EdgeDirection::In,
        EdgeDirection::In => EdgeDirection::Out,
        EdgeDirection::Both => EdgeDirection::Both,
    }
}

/// `entity` as a check reads it, with the aspects in `reads`, or `None`
/// when it does not stand on the candidate. Every read is tracked.
pub(super) fn read_row(
    draft: &mut Draft,
    entity: EntityId,
    reads: &[SchemaAspectId],
) -> Result<Option<ScopedRow>, Error> {
    row_image(draft, entity, reads, false)
}

/// Both sides use the same field order and point fence, including the
/// old placement when a row moves or disappears.
pub(super) fn row_image(
    draft: &mut Draft,
    entity: EntityId,
    reads: &[SchemaAspectId],
    before: bool,
) -> Result<Option<ScopedRow>, Error> {
    let placement = if before {
        draft
            .get_committed(&directory_key(entity))?
            .map(|cell| DirectoryRow::decode(&cell))
            .transpose()?
    } else {
        locate(draft, entity)?
    };
    let Some(placement) = placement else {
        return Ok(None);
    };
    let mut aspects = Vec::with_capacity(reads.len());
    for aspect in reads {
        let key = aspect_key(placement, entity, *aspect);
        let cell = if before {
            draft.get_committed(&key)?
        } else {
            draft.get(&key)?
        };
        let cell = cell.map(|cell| cell.materialize(draft.base().pages()));
        aspects.push(cell.transpose()?.map(|cell| cell.to_vec()));
    }
    Ok(Some(ScopedRow {
        entity,
        scope: placement.scope,
        aspects,
        neighbors: Vec::new(),
        before: None,
        deleted: false,
    }))
}

/// Track both images, including the missing side of a birth or deletion.
pub(super) fn transition(
    draft: &mut Draft,
    entity: EntityId,
    fields: &[SchemaAspectId],
) -> Result<Option<ScopedRow>, Error> {
    let prior = row_image(draft, entity, fields, true)?;
    let mut row = match read_row(draft, entity, fields)? {
        Some(row) => row,
        None => {
            let Some(old) = &prior else { return Ok(None) };
            ScopedRow {
                entity,
                scope: old.scope,
                aspects: Vec::new(),
                neighbors: Vec::new(),
                before: None,
                deleted: true,
            }
        }
    };
    row.before = Some(match prior {
        None => RowBefore::Absent,
        Some(old) => RowBefore::Stood {
            scope: old.scope,
            aspects: old.aspects,
        },
    });
    Ok(Some(row))
}

/// Walk each path in declaration order for every subject. The candidate
/// does not change during this check, so consecutive paths to the same
/// endpoint can share its tracked read. Keep one row per declaration.
pub(super) fn neighbors(
    paths: Paths<'_>,
    draft: &mut Draft,
    subjects: &mut [ScopedRow],
    mut access: Option<&mut super::RuleAccess<'_>>,
) -> Result<(), Error> {
    let name = paths.name;
    let mut paths: Vec<_> = (paths.follows.iter())
        .map(|follow| (follow, follow.route(), None::<ScopedRow>))
        .collect();
    // Every miss scans the tracked draft. Replay only within this fixed
    // candidate, through the same per-level deduplication and row limit.
    let mut memo = (subjects.len() > 1).then(PathMemo::default);
    for subject in subjects {
        subject.neighbors = Vec::with_capacity(paths.len());
        for (follow, route, last) in &mut paths {
            if subject.deleted {
                subject.neighbors.push(Vec::new());
                continue;
            }
            let filtered = access.is_some();
            let mut admit = |draft: &mut Draft, id| match &mut access {
                Some(reader) => reader.visible(draft, id, &[]),
                None => Ok(true),
            };
            let walked = draft_path(
                draft,
                route,
                subject.entity,
                MAX_FOLLOW_NODES,
                memo.as_mut(),
                if filtered { Some(&mut admit) } else { None },
            )?;
            if walked.truncated() {
                return Err(Error::FollowBudget {
                    rule: name,
                    limit: MAX_FOLLOW_NODES,
                });
            }
            let mut rows = Vec::with_capacity(1);
            for (distance, reached) in walked.steps() {
                if *distance != route.len() || Some(reached.table()) != follow.table() {
                    continue;
                }
                if last.as_ref().is_none_or(|row| row.entity != *reached) {
                    if let Some(reader) = &mut access
                        && !reader.visible(draft, *reached, &follow.reads)?
                    {
                        return Err(Error::Schema("a followed row requires full disclosure"));
                    }
                    *last = read_row(draft, *reached, &follow.reads)?;
                }
                rows.extend(last.iter().cloned());
            }
            subject.neighbors.push(rows);
        }
    }
    Ok(())
}
