//! Footprint versions: for one audience (a posture on a branch, over the
//! commits of one relation epoch), the identity of what each table, row,
//! field and declared adjacency discloses at a commit. A version is the
//! commit at which content was last seen to change, so equal versions name equal
//! disclosed content. Versions advance from the audience's previous commit
//! by the disclosed rows that differ since it, so a commit costs what it
//! changed, and an edit of one row leaves every other row's version where
//! it was. When the previous commit cannot
//! be diffed against (it left the branch, or too much changed), every
//! version restarts at the new commit: a counted, correct fallback.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, TableId};

use crate::Error;

/// How many changed row fields one audience tracks before it restarts.
const ROW_CAP: usize = 4096;
/// How many commits' versions one audience keeps.
const COMMITS_KEPT: usize = 64;
/// How many audiences the clock follows.
const AUDIENCES_KEPT: usize = 256;

/// A row field or a relation's disclosed adjacency. Relation kinds and
/// field aspects may have the same numeric id.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Cell {
    Field(EntityId, SchemaAspectId),
    Adjacency(u32),
    Incident(u32, EntityId),
}

/// The disclosed content identity of every table, row and field at one
/// commit.
pub(crate) struct Versions {
    base: CommitId,
    tables: BTreeMap<TableId, CommitId>,
    rows: BTreeMap<EntityId, CommitId>,
    fields: BTreeMap<(TableId, SchemaAspectId), CommitId>,
    cells: BTreeMap<Cell, CommitId>,
}

impl Versions {
    pub(crate) fn fresh(base: CommitId) -> Self {
        Self {
            base,
            tables: BTreeMap::new(),
            rows: BTreeMap::new(),
            fields: BTreeMap::new(),
            cells: BTreeMap::new(),
        }
    }

    pub(crate) fn table(&self, table: TableId) -> CommitId {
        self.tables.get(&table).copied().unwrap_or(self.base)
    }

    pub(crate) fn row(&self, entity: EntityId) -> CommitId {
        self.rows.get(&entity).copied().unwrap_or(self.base)
    }

    /// The version of field aspect `aspect` across every row of `table`.
    pub(crate) fn field(&self, table: TableId, aspect: SchemaAspectId) -> CommitId {
        self.fields
            .get(&(table, aspect))
            .copied()
            .unwrap_or(self.base)
    }

    pub(crate) fn cell(&self, cell: Cell) -> CommitId {
        self.cells.get(&cell).copied().unwrap_or(self.base)
    }

    /// Advance changed fields and adjacency to `commit`. Only a field
    /// change also moves the versions of its containing row and table.
    pub(crate) fn advanced(&self, commit: CommitId, changed: &BTreeSet<Cell>) -> Self {
        let mut next = Self {
            base: self.base,
            tables: self.tables.clone(),
            rows: self.rows.clone(),
            fields: self.fields.clone(),
            cells: self.cells.clone(),
        };
        for &cell in changed {
            if let Cell::Field(entity, aspect) = cell {
                next.rows.insert(entity, commit);
                next.tables.insert(entity.table(), commit);
                next.fields.insert((entity.table(), aspect), commit);
            }
            next.cells.insert(cell, commit);
        }
        next
    }
}

/// One audience's versions: the latest commit it advanced to, and the
/// versions of the commits it saw most recently.
#[derive(Default)]
struct Line {
    latest: Option<CommitId>,
    seen: BTreeMap<CommitId, (u64, Arc<Versions>)>,
    used: u64,
}

/// One audience: a disclosure posture's bytes, the branch it reads, and
/// the relation epoch of the commit read. The posture names the head's
/// edges, but a historical commit is disclosed through its own edges too,
/// so two commits under one posture differ by their rows' changes alone
/// only when they share an epoch; versions never advance across epochs.
/// The final component isolates an owner-scoped relation. Its clock
/// advances only on those readings, including across intervening row reads.
pub(crate) type Audience = (
    [u8; 32],
    BranchId,
    CommitId,
    Option<(&'static str, Option<&'static [worth_query_decl::FieldId]>)>,
);

/// The versions of every audience the home's memo followed recently.
#[derive(Default)]
pub(crate) struct FootprintClock {
    lines: BTreeMap<Audience, Line>,
    tick: u64,
    restarts: u64,
}

/// The disclosed row fields that differ between a previous commit and the
/// one asked about; `None` when the two cannot be diffed within the bound.
pub(crate) type ChangedSince<'d> =
    &'d mut dyn FnMut(CommitId) -> Result<Option<BTreeSet<Cell>>, Error>;

impl FootprintClock {
    /// The versions `audience` sees at `commit`, advanced from the latest
    /// commit it saw by what `changed_since` reports.
    pub(crate) fn at(
        &mut self,
        audience: Audience,
        commit: CommitId,
        changed_since: ChangedSince<'_>,
    ) -> Result<Arc<Versions>, Error> {
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        let line = self.lines.entry(audience).or_default();
        line.used = tick;
        if let Some((used, versions)) = line.seen.get_mut(&commit) {
            *used = tick;
            return Ok(versions.clone());
        }
        let previous = (line.latest)
            .and_then(|latest| line.seen.get(&latest).map(|(_, v)| (latest, v.clone())));
        let followed = previous.is_some();
        let advanced = match previous {
            Some((latest, versions)) => match changed_since(latest)? {
                Some(changed) if versions.cells.len() + changed.len() <= ROW_CAP => {
                    Some(versions.advanced(commit, &changed))
                }
                Some(_) | None => None,
            },
            None => None,
        };
        let versions = Arc::new(advanced.unwrap_or_else(|| {
            self.restarts += u64::from(followed);
            Versions::fresh(commit)
        }));
        let line = self.lines.entry(audience).or_default();
        line.latest = Some(commit);
        line.seen.insert(commit, (tick, versions.clone()));
        if line.seen.len() > COMMITS_KEPT {
            let oldest = line.seen.iter().min_by_key(|(_, (used, _))| *used);
            if let Some(oldest) = oldest.map(|(commit, _)| *commit) {
                line.seen.remove(&oldest);
            }
        }
        self.retire_audiences();
        Ok(versions)
    }

    /// How many times an audience's versions restarted because its
    /// previous commit could not be diffed against.
    pub(crate) fn restarts(&self) -> u64 {
        self.restarts
    }

    /// Lets go of the audiences used least recently past the bound.
    fn retire_audiences(&mut self) {
        while self.lines.len() > AUDIENCES_KEPT {
            let oldest = self.lines.iter().min_by_key(|(_, line)| line.used);
            match oldest.map(|(audience, _)| *audience) {
                Some(audience) => drop(self.lines.remove(&audience)),
                None => break,
            }
        }
    }
}
