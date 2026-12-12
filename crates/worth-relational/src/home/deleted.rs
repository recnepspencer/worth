//! Entities a merge deletes. A merge writes rows, never an entity's delete,
//! so whatever that delete would have taken with it is settled here, on
//! the merged draft, whichever keys the caller merged: a derived output or
//! presence row of the dead entity goes; an authored row, an edge (owned
//! by both its endpoints) or a live name that one side still gives it is a
//! [`ConflictKind::ModifyDelete`] on that row. Choosing the side that
//! lacks it removes it (an edge's two halves together, and the row an
//! identified edge follows); choosing the side
//! that modified it keeps the entity: its placement and every row that
//! side gives it come back, so the delete is undone rather than the edit
//! lost. Every name record the merge touched is held by a live holder
//! after it, so a name never outlives its entity or edge, however it died.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, SchemaAspectId};

use crate::constraints::stands;
use crate::git::{settle_dead_name, ConflictKind, MergeConflict, MergeSides, Resolutions, Side};
use crate::naming::{held_by, is_lineage_row, NameHolder, NameState, Record, RelationEdge};
use crate::rows::{
    all_edges, directory_key, locate, Cell, ClusterSpec, DirectoryRow, Draft, Edge, RowKey,
    RowSpace, Scope, PRESENCE, RESERVED_CLUSTERS,
};
use crate::Error;
use worth_value::PersistentNameId;

/// What settling a merge's deleted entities reads.
pub(super) struct Deletions<'a> {
    pub(super) graphs: Option<&'a super::merge_graph::Graphs>,
    pub(super) sides: &'a MergeSides<'a>,
    pub(super) derived: &'a BTreeSet<SchemaAspectId>,
    pub(super) resolutions: &'a Resolutions,
    pub(super) clock: u64,
}

/// A restored entity takes every authored row from its keeper, even
/// when an earlier field decision selected the other side.
pub(super) struct Settled {
    pub(super) writes: Vec<(RowKey, Option<Cell>)>,
    pub(super) conflicts: Vec<MergeConflict>,
    pub(super) restored: BTreeMap<EntityId, Side>,
}

/// The conflicts found so far, and every row already a conflict.
struct Found {
    conflicts: Vec<MergeConflict>,
    reported: BTreeSet<RowKey>,
}

impl Found {
    fn push(&mut self, conflict: MergeConflict) {
        if self.reported.insert(conflict.key) {
            self.conflicts.push(conflict);
        }
    }
}

impl Deletions<'_> {
    /// Settles every entity a key of `keys` names (both endpoints of an
    /// edge) that `rows` no longer places. Rows already in `conflicted`
    /// stay the conflicts they are.
    pub(super) fn settle(
        &self,
        rows: &mut Draft,
        keys: &BTreeSet<RowKey>,
        conflicted: &BTreeSet<RowKey>,
    ) -> Result<Settled, Error> {
        let mut named: BTreeMap<EntityId, BTreeSet<u64>> = BTreeMap::new();
        for key in keys.iter().filter(|key| key.scope() == Scope::Branch) {
            for entity in endpoints(key).into_iter().flatten() {
                let clusters = named.entry(entity).or_default();
                if key.cluster() < RESERVED_CLUSTERS {
                    clusters.insert(key.cluster());
                }
            }
        }
        let (mut writes, mut edges) = (Vec::new(), BTreeSet::new());
        let mut restored = BTreeMap::new();
        let mut found = Found {
            conflicts: Vec::new(),
            reported: conflicted.clone(),
        };
        for (entity, mut clusters) in named {
            if locate(rows, entity)?.is_some() {
                continue;
            }
            if let Some((side, keeper)) = self.kept_by(entity, keys)? {
                writes.extend(restore(rows, (keeper, self.derived), entity, self.graphs)?);
                restored.insert(entity, side);
                continue;
            }
            for side in self
                .sides
                .bases
                .iter()
                .chain([self.sides.target, self.sides.source])
            {
                if let Some(row) = side.get(&directory_key(entity))? {
                    clusters.insert(DirectoryRow::decode(row.cell())?.cluster);
                }
            }
            let mut left = Vec::new();
            for cluster in clusters {
                let range = RowKey::entity_range(Scope::Branch, cluster, entity);
                rows.scan(&range, |key, _| left.push(*key))?;
            }
            for range in all_edges(entity) {
                rows.scan(&range, |key, _| left.push(*key))?;
            }
            for key in left {
                let edge = Edge::from_row(&key);
                if let Some(edge) = edge {
                    if !edges.insert(edge) {
                        continue;
                    }
                    if self.graphs.is_some_and(|g| g.owns_edge(edge))
                        || self.removable(&key, &mut found)?
                    {
                        // An identified edge's row goes with it, as an
                        // action's delete of the endpoint takes it.
                        let followed = edge.row(rows)?;
                        edge.delete(rows)?;
                        writes.push((key, None));
                        if let Some(row) = followed {
                            writes.extend(self.drop_row(rows, row, &mut found)?);
                        }
                    }
                    // Its name is settled whether or not the edge is, so
                    // one preview shows every conflict the delete meets.
                    let relation = RelationEdge::new(edge.kind, edge.from, edge.to);
                    self.holder(rows, NameHolder::Relation(relation), &mut found)?;
                } else if key.aspect() == PRESENCE
                    || self.derived.contains(&key.aspect())
                    || self.removable(&key, &mut found)?
                {
                    rows.delete(key)?;
                    writes.push((key, None));
                }
            }
            self.holder(rows, NameHolder::Entity(entity), &mut found)?;
        }
        // A name record either side wrote names a holder that must still
        // live: an unplaced entity, or an edge removed or on a dead
        // endpoint, cannot hold it.
        for key in keys.iter().filter(|key| is_lineage_row(key)) {
            let Some(cell) = rows.get(key)? else {
                continue;
            };
            let record = Record::decode(&cell)?;
            if let NameState::Live { holder } = record.state
                && !stands(rows, holder)?
            {
                self.name(rows, record.name, &mut found)?;
            }
        }
        // An edge either side wrote that no longer stands takes the name it
        // holds, found through its holder index: a replayed removal carries
        // no lineage row of the name the branch gave the edge since.
        for key in keys {
            let Some(edge) = Edge::from_row(key) else {
                continue;
            };
            let holder = NameHolder::Relation(RelationEdge::new(edge.kind, edge.from, edge.to));
            if !stands(rows, holder)? {
                self.holder(rows, holder, &mut found)?;
            }
        }
        Ok(Settled {
            writes,
            conflicts: found.conflicts,
            restored,
        })
    }

    /// The side the caller kept `entity` on: one still placing it, chosen
    /// for an application row of the entity that side holds (the row it
    /// modified while the other side deleted the entity).
    fn kept_by(
        &self,
        entity: EntityId,
        keys: &BTreeSet<RowKey>,
    ) -> Result<Option<(Side, &RowSpace)>, Error> {
        let rows = keys
            .iter()
            .filter(|key| key.bundled() && key.entity() == entity);
        for key in rows {
            let Some(side) = self.resolutions.choice(key) else {
                continue;
            };
            let keeper = match side {
                Side::Target => self.sides.target,
                Side::Source => self.sides.source,
            };
            if keeper.get(&directory_key(entity))?.is_some() && keeper.get(key)?.is_some() {
                return Ok(Some((side, keeper)));
            }
        }
        Ok(None)
    }

    /// Removes `entity`'s placement and every row of its entity range, and
    /// settles the name it held.
    fn drop_row(
        &self,
        rows: &mut Draft,
        entity: EntityId,
        found: &mut Found,
    ) -> Result<Vec<(RowKey, Option<Cell>)>, Error> {
        let Some(placement) = locate(rows, entity)? else {
            return Ok(Vec::new());
        };
        self.holder(rows, NameHolder::Entity(entity), found)?;
        let mut keys = vec![directory_key(entity)];
        let range = RowKey::entity_range(Scope::Branch, placement.cluster, entity);
        rows.scan(&range, |key, _| keys.push(*key))?;
        for key in &keys {
            rows.delete(*key)?;
        }
        Ok(keys.into_iter().map(|key| (key, None)).collect())
    }

    /// Whether `key`, which one side gives a dead entity, leaves: only when
    /// the caller chose a side that lacks it; otherwise it is a conflict.
    fn removable(&self, key: &RowKey, found: &mut Found) -> Result<bool, Error> {
        if found.reported.contains(key) {
            return Ok(false);
        }
        let absent = match self.resolutions.choice(key) {
            Some(Side::Target) => self.sides.target.get(key)?.is_none(),
            Some(Side::Source) => self.sides.source.get(key)?.is_none(),
            None => false,
        };
        if !absent {
            found.push(MergeConflict::new(*key, ConflictKind::ModifyDelete));
        }
        Ok(absent)
    }

    /// Settles the live name a dead `holder` holds, if any.
    fn holder(&self, rows: &mut Draft, holder: NameHolder, found: &mut Found) -> Result<(), Error> {
        match held_by(rows, holder)? {
            Some(name) => self.name(rows, name, found),
            None => Ok(()),
        }
    }

    fn name(
        &self,
        rows: &mut Draft,
        name: PersistentNameId,
        found: &mut Found,
    ) -> Result<(), Error> {
        let sides = (self.sides.target, self.sides.source);
        let at = (self.clock, &found.reported);
        if let Some(conflict) = settle_dead_name(rows, sides, name, self.resolutions, at)? {
            found.push(conflict);
        }
        Ok(())
    }
}

/// The entities a row belongs to, as its cluster's spec declares them: an
/// application or directory row's entity, or both endpoints of an edge
/// row. Other system rows, and a row in no declared cluster, belong to
/// none.
fn endpoints(key: &RowKey) -> [Option<EntityId>; 2] {
    ClusterSpec::declared(key.cluster()).map_or([None, None], |spec| spec.endpoints.of(key))
}

/// Puts `entity` back as `keeper` holds it: its placement, every row of
/// its entity range but its derived outputs, and each edge whose other
/// endpoint the merge keeps. Answers every row written. Outputs stay as
/// the target holds them, never merged: the seal settles them from the
/// rows restored, moving their unique claims with every other output's.
fn restore(
    rows: &mut Draft,
    (keeper, derived): (&RowSpace, &BTreeSet<SchemaAspectId>),
    entity: EntityId,
    graphs: Option<&super::merge_graph::Graphs>,
) -> Result<Vec<(RowKey, Option<Cell>)>, Error> {
    let mut kept: Vec<(RowKey, Cell)> = Vec::new();
    let Some(directory) = keeper.get(&directory_key(entity))? else {
        return Ok(Vec::new());
    };
    let cluster = DirectoryRow::decode(directory.cell())?.cluster;
    kept.push((directory_key(entity), directory.cell().clone()));
    keeper.scan(
        &RowKey::entity_range(Scope::Branch, cluster, entity),
        |key, atom| {
            if !derived.contains(&key.aspect()) {
                kept.push((*key, atom.cell().clone()));
            }
        },
    )?;
    // An edge comes back as the keeper holds it: an identified edge still
    // naming the row it follows.
    let mut edges = Vec::new();
    for range in all_edges(entity) {
        keeper.scan(&range, |key, atom| {
            edges.extend(Edge::from_row(key).map(|edge| (edge, atom.cell().clone())));
        })?;
    }
    for (key, cell) in &kept {
        rows.put(*key, cell.clone())?;
    }
    for (edge, fields) in edges {
        if graphs.is_some_and(|g| g.owns_edge(edge)) {
            continue;
        }
        let other = if edge.from == entity {
            edge.to
        } else {
            edge.from
        };
        if locate(rows, other)?.is_some() {
            edge.put_cell(rows, fields)?;
        }
    }
    Ok(kept
        .into_iter()
        .map(|(key, cell)| (key, Some(cell)))
        .collect())
}
