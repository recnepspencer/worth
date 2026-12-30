//! A merge writes individual rows. Settle the rest of each delete on
//! the merged draft. Presence and derived outputs go, but surviving
//! authored rows, edges and names raise [`ConflictKind::ModifyDelete`].
//! Keeping a modified application row, or the directory row of an entity
//! that moved, restores the entity whole ([`restore`]). Removing an edge
//! takes both halves and its identified row. No name outlives its holder.

mod links;
mod restore;

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, SchemaAspectId};

use crate::Error;
use worth_relational::{
    all_edges, directory_key, locate, ClusterSpec, Draft, Edge, RowKey, RowSpace, Scope,
    StoredCell, PRESENCE, RESERVED_CLUSTERS,
};
use worth_relational::{held_by, is_lineage_row, NameHolder, NameState, Record, RelationEdge};
use worth_relational::{
    settle_dead_name, ConflictKind, MergeConflict, MergeSides, Resolutions, Side,
};
use worth_relational::{stands, Remap, Schema};
use worth_value::PersistentNameId;

use self::restore::Restored;

/// What settling a merge's deleted entities reads.
pub(super) struct Deletions<'a> {
    pub(super) schema: &'a Schema,
    pub(super) sides: &'a MergeSides<'a>,
    pub(super) derived: &'a BTreeSet<SchemaAspectId>,
    pub(super) resolutions: &'a Resolutions,
    pub(super) clock: u64,
    pub(super) remap: &'a Remap,
}

/// A restored entity takes every authored row from its keeper, even
/// when an earlier field decision selected the other side.
pub(super) struct Settled {
    pub(super) writes: Vec<(RowKey, Option<StoredCell>)>,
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
        if self.reported.insert(conflict.row_key()) {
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
        named.retain(|entity, _| !self.schema.emitted(entity.table()));
        let mut restored = Restored::default();
        let mut sources = BTreeSet::new();
        for &id in named.keys() {
            let kept = if locate(rows, id)?.is_some() {
                if !self.schema.links(id.table()).is_empty() {
                    sources.insert(id);
                }
                self.move_kept_by(id)?
            } else {
                if !self.sides.target_descends {
                    self.incoming(rows, id, &mut sources)?;
                }
                self.kept_by(id, keys)?
            };
            if let Some(side) = kept {
                restored.pending.push_back((id, side));
            }
        }
        // Reach closure before consuming any deletion. A wave places all
        // its keepers before testing references, so id order cannot hide a
        // link or make a provisional absence a conflict. Each authored row
        // enters entities once, even in a cycle of raw and bound links.
        while !restored.pending.is_empty() || !sources.is_empty() {
            while let Some((id, side)) = restored.pending.pop_front() {
                if !self.schema.emitted(id.table()) && !restored.entities.contains_key(&id) {
                    self.restore(rows, (id, side), &mut restored)?;
                    sources.insert(id);
                }
            }
            for id in std::mem::take(&mut sources) {
                self.follow_links(rows, id, &mut restored)?;
            }
        }
        let mut found = Found {
            conflicts: Vec::new(),
            reported: conflicted.clone(),
        };
        for (key, target) in restored.missing {
            if locate(rows, target)?.is_none() {
                found.push(MergeConflict::new(key, ConflictKind::ModifyDelete));
            }
        }
        // Only deletions remain. Neither half of a bound edge participates
        // in cleanup, and no cleanup can introduce a new authored field.
        let (mut writes, mut edges) = (restored.writes, BTreeSet::new());
        for (entity, mut clusters) in named {
            if locate(rows, entity)?.is_some() {
                continue;
            }
            let sides = self.sides;
            for side in sides.bases.iter().chain([sides.target, sides.source]) {
                if let Some(at) = side.placement(entity)? {
                    clusters.insert(at.cluster);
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
                if self.schema.emitted_row(&key) {
                    continue;
                }
                if let Some(edge) = Edge::from_row(&key) {
                    // A bound edge has no independent lifetime. The landing
                    // rebuilds both halves from the final source field.
                    if self.bound(edge) || !edges.insert(edge) {
                        continue;
                    }
                    if self.removable(&key, &mut found)? {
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
                    || self.schema.is_topological_rank(&key)
                    || self.removable(&key, &mut found)?
                {
                    rows.delete(key)?;
                    writes.push((key, None));
                }
            }
            self.holder(rows, NameHolder::Entity(entity), &mut found)?;
        }
        let pending = |id: EntityId| self.schema.emitted(id.table());
        // A name record either side wrote names a holder that must still
        // live: an unplaced entity, or an edge removed or on a dead
        // endpoint, cannot hold it.
        for key in keys.iter().filter(|key| is_lineage_row(key)) {
            let Some(cell) = rows.get(key)? else {
                continue;
            };
            let record = Record::decode(&cell)?;
            if let NameState::Live { holder } = record.state
                && !stands(rows, holder, pending)?
            {
                self.name(rows, record.name, &mut found)?;
            }
        }
        // An edge either side wrote that no longer stands takes the name it
        // holds, found through its holder index: a replayed removal carries
        // no lineage row of the name the branch gave the edge since.
        for edge in keys.iter().filter_map(Edge::from_row) {
            let edge = self.remap.edge(edge);
            let holder = NameHolder::Relation(RelationEdge::new(edge.kind, edge.from, edge.to));
            if !stands(rows, holder, pending)? {
                self.holder(rows, holder, &mut found)?;
            }
        }
        Ok(Settled {
            writes,
            conflicts: found.conflicts,
            restored: restored.entities,
        })
    }

    /// The side the caller kept `entity` on: one still placing it, chosen
    /// for an application row of the entity that side holds (the row it
    /// modified while the other side deleted the entity).
    fn kept_by(&self, entity: EntityId, keys: &BTreeSet<RowKey>) -> Result<Option<Side>, Error> {
        let rows = keys
            .iter()
            .filter(|key| key.bundled() && key.entity() == entity);
        for key in rows {
            let Some(side) = self.resolutions.choice(key) else {
                continue;
            };
            let keeper = self.rows_on(side);
            if keeper.get(&directory_key(entity))?.is_some() && keeper.get(key)?.is_some() {
                return Ok(Some(side));
            }
        }
        Ok(None)
    }

    /// The side the caller kept placed `entity` on over the side that
    /// deleted it: the one whose directory row was chosen, which it moved.
    /// Only its directory row is in dispute, so the edges and rows the
    /// delete took with it are still to be put back.
    fn move_kept_by(&self, entity: EntityId) -> Result<Option<Side>, Error> {
        let key = directory_key(entity);
        let (target, source) = (self.sides.target, self.sides.source);
        let (side, keeper, other) = match self.resolutions.choice(&key) {
            Some(Side::Target) => (Side::Target, target, source),
            Some(Side::Source) => (Side::Source, source, target),
            None => return Ok(None),
        };
        let kept = keeper.get(&key)?.is_some() && other.get(&key)?.is_none();
        Ok(kept.then_some(side))
    }

    fn rows_on(&self, side: Side) -> &RowSpace {
        match side {
            Side::Target => self.sides.target,
            Side::Source => self.sides.source,
        }
    }

    /// Removes `entity`'s placement and every row of its entity range, and
    /// settles the name it held.
    fn drop_row(
        &self,
        rows: &mut Draft,
        entity: EntityId,
        found: &mut Found,
    ) -> Result<Vec<(RowKey, Option<StoredCell>)>, Error> {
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
            Some(Side::Source) => self.remap.source_absent(self.sides.source, key)?,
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
        let map = &|cell: &mut StoredCell| self.remap.fields(cell);
        if let Some(conflict) = settle_dead_name(rows, sides, map, name, self.resolutions, at)? {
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
