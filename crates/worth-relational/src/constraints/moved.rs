//! What one movement of a governed ref changed, as its gates judge it.

use std::collections::BTreeSet;

use worth_id::{EntityId, SchemaAspectId};

use super::followed::{reach, read_row, Paths, Touched};
use crate::rows::{
    aspect_key, directory_key, DirectoryRow, Draft, Edge, RowChange, RowDiffed, RowKey, RowRead,
    RowSpace, Scope, SystemCluster, RESERVED_CLUSTERS,
};
use crate::schema::{RowBefore, ScopedRow};
use crate::Error;

/// What a gated movement changed: the rows its target held before it,
/// every entity whose own rows it created, edited, moved or deleted, and
/// every edge it added or removed.
pub struct Moved {
    pub(super) before: RowSpace,
    changed: BTreeSet<EntityId>,
    added: Vec<Edge>,
    removed: Vec<Edge>,
}

impl Moved {
    /// A sealing draft's movement, from the rows it began on.
    pub(crate) fn of_draft(draft: &Draft) -> Result<Self, Error> {
        let changes = draft.changes()?;
        let sides = |c: &RowChange| (c.key, c.before.is_some(), c.after.is_some());
        Ok(Self::of(draft.base(), changes.iter().map(sides)))
    }

    /// A ref move from `before` to `after`, from their structural diff.
    pub fn between(before: &RowSpace, after: &RowSpace) -> Result<Self, Error> {
        let (diffed, _) = before.diff(after)?;
        let sides = |row: &RowDiffed| (row.key, row.before.is_some(), row.after.is_some());
        Ok(Self::of(before, diffed.iter().map(sides)))
    }

    /// A destination-only policy needs no changed-row enumeration.
    pub(crate) fn unchanged(before: &RowSpace) -> Self {
        Self::of(before, std::iter::empty())
    }

    /// Each changed key with whether it held a row before and after.
    fn of(before: &RowSpace, keys: impl Iterator<Item = (RowKey, bool, bool)>) -> Self {
        let directory = SystemCluster::Directory.id();
        let mut moved = Self {
            before: before.clone(),
            changed: BTreeSet::new(),
            added: Vec::new(),
            removed: Vec::new(),
        };
        for (key, stood, stands) in keys.filter(|(key, _, _)| key.scope() == Scope::Branch) {
            if key.cluster() < RESERVED_CLUSTERS || key.cluster() == directory {
                moved.changed.insert(key.entity());
            } else if let Some(edge) = Edge::from_out_row(&key) {
                match (stood, stands) {
                    (false, true) => moved.added.push(edge),
                    (true, false) => moved.removed.push(edge),
                    _ => {}
                }
            }
        }
        moved
    }

    /// How `entity` stood before the movement, read untracked from the
    /// rows it began on: the fence re-proves the same aspects read after.
    pub(super) fn before(
        &self,
        entity: EntityId,
        reads: &[SchemaAspectId],
    ) -> Result<RowBefore, Error> {
        if !self.changed.contains(&entity) {
            return Ok(RowBefore::Unchanged);
        }
        let Some(placed) = self.before.row(&directory_key(entity))? else {
            return Ok(RowBefore::Absent);
        };
        let placement = DirectoryRow::decode(&placed)?;
        let mut aspects = Vec::with_capacity(reads.len());
        for aspect in reads {
            let cell = self.before.row(&aspect_key(placement, entity, *aspect))?;
            let cell = cell.map(|cell| cell.materialize(self.before.pages()));
            aspects.push(cell.transpose()?.map(|cell| cell.to_vec()));
        }
        Ok(RowBefore::Stood {
            scope: placement.scope,
            aspects,
        })
    }

    /// The rows of `table` the movement deleted, each as it stood, every
    /// one of `standing` (the changed rows standing after) left out.
    pub(super) fn deleted(
        &self,
        (table, reads): (worth_id::TableId, &[SchemaAspectId]),
        standing: &[ScopedRow],
    ) -> Result<Vec<ScopedRow>, Error> {
        let stands: BTreeSet<_> = standing.iter().map(|r| r.entity).collect();
        let mut deleted = Vec::new();
        for entity in (self.changed.iter()).filter(|e| e.table() == table && !stands.contains(e)) {
            let before = self.before(*entity, reads)?;
            if let RowBefore::Stood { scope, .. } = &before {
                deleted.push(ScopedRow {
                    entity: *entity,
                    scope: *scope,
                    aspects: Vec::new(),
                    neighbors: Vec::new(),
                    before: Some(before.clone()),
                    deleted: true,
                });
            }
        }
        Ok(deleted)
    }

    /// The changed rows, and each row of `paths`' table behind a link this
    /// movement changed or a row it changed as the path shows it: a reached
    /// row moved only in what its owner keeps to itself moves no gate.
    pub(super) fn reaching(
        &self,
        paths: Paths<'_>,
        draft: &mut Draft,
    ) -> Result<BTreeSet<EntityId>, Error> {
        let mut reaching = self.changed.clone();
        for follow in paths.follows {
            let mut shown = BTreeSet::new();
            for entity in (self.changed.iter()).filter(|e| Some(e.table()) == follow.table()) {
                let was = match self.before(*entity, &follow.reads)? {
                    RowBefore::Stood { aspects, .. } => Some(aspects),
                    RowBefore::Unchanged | RowBefore::Absent => None,
                };
                let now = read_row(draft, *entity, &follow.reads)?.map(|row| row.aspects);
                if was != now {
                    shown.insert(*entity);
                }
            }
            let touched = Touched {
                rows: &shown,
                added: &self.added,
                removed: &self.removed,
            };
            let follows = std::slice::from_ref(follow);
            reach(Paths { follows, ..paths }, draft, &touched, &mut reaching)?;
        }
        Ok(reaching)
    }
}
