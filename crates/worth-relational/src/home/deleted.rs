//! Entities a merge deletes. A merge writes rows, never an entity's delete,
//! so whatever that delete would have taken with it is settled here, on
//! the merged draft, whichever keys the caller merged: a derived output or
//! presence row of the dead entity goes; an authored row, an edge (owned
//! by both its endpoints) or a live name that one side still gives it is a
//! [`ConflictKind::ModifyDelete`] on that row, resolved only by choosing a
//! side that lacks it, which removes it (an edge's two halves together).
//! Every name record the merge touched is held by a live holder after it,
//! so a name never outlives its entity or edge, however it died.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, SchemaAspectId};

use crate::constraints::{all_edges, directory_key, locate, out_key, Edge, Placement};
use crate::git::{
    held_by, settle_dead_name, ConflictKind, MergeConflict, MergeSides, Resolutions, Side,
};
use crate::naming::{is_lineage_row, NameHolder, Record, RelationEdge};
use crate::rows::{Draft, RowKey, Scope, SystemCluster, PRESENCE, RESERVED_CLUSTERS};
use crate::Error;
use worth_value::PersistentNameId;

/// What settling a merge's deleted entities reads.
pub(super) struct Deletions<'a> {
    pub(super) sides: &'a MergeSides<'a>,
    pub(super) derived: &'a BTreeSet<SchemaAspectId>,
    pub(super) resolutions: &'a Resolutions,
    pub(super) clock: u64,
}

/// The rows settling removed, and the conflicts it found.
pub(super) type Settled = (Vec<RowKey>, Vec<MergeConflict>);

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
        let (mut removed, mut edges) = (Vec::new(), BTreeSet::new());
        let mut found = Found {
            conflicts: Vec::new(),
            reported: conflicted.clone(),
        };
        for (entity, mut clusters) in named {
            if locate(rows, entity)?.is_some() {
                continue;
            }
            for side in self
                .sides
                .bases
                .iter()
                .chain([self.sides.target, self.sides.source])
            {
                if let Some(row) = side.get(&directory_key(entity))? {
                    clusters.insert(Placement::decode(row.cell())?.cluster);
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
                let edge = Edge::from_out_row(&key).or_else(|| Edge::from_in_row(&key));
                if let Some(edge) = edge {
                    if !edges.insert(edge) {
                        continue;
                    }
                    if self.removable(&key, &mut found)? {
                        edge.delete(rows)?;
                        removed.push(key);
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
                    removed.push(key);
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
            if record.live && !holds(rows, record.holder)? {
                self.name(rows, record.name, &mut found)?;
            }
        }
        // An edge either side wrote that no longer stands takes the name it
        // holds, found through its holder index: a replayed removal carries
        // no lineage row of the name the branch gave the edge since.
        for key in keys {
            let Some(edge) = Edge::from_out_row(key).or_else(|| Edge::from_in_row(key)) else {
                continue;
            };
            let holder = NameHolder::Relation(RelationEdge::new(edge.kind, edge.from, edge.to));
            if !holds(rows, holder)? {
                self.holder(rows, holder, &mut found)?;
            }
        }
        Ok((removed, found.conflicts))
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
            found.push(MergeConflict {
                key: *key,
                kind: ConflictKind::ModifyDelete,
            });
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

/// Whether `holder` still stands on the merged rows: a placed entity, or
/// an edge whose row and both endpoints remain.
fn holds(rows: &mut Draft, holder: NameHolder) -> Result<bool, Error> {
    Ok(match holder {
        NameHolder::Entity(entity) => locate(rows, entity)?.is_some(),
        NameHolder::Relation(edge) => {
            rows.get(&out_key(edge.from(), edge.relation(), edge.to()))?
                .is_some()
                && locate(rows, edge.from())?.is_some()
                && locate(rows, edge.to())?.is_some()
        }
        NameHolder::Group => true,
    })
}

/// The entities a row belongs to: an application or directory row's
/// entity, or both endpoints of an edge row. Hash-keyed system rows belong
/// to none.
fn endpoints(key: &RowKey) -> [Option<EntityId>; 2] {
    let cluster = key.cluster();
    let edge = [SystemCluster::RelationOut, SystemCluster::RelationIn]
        .iter()
        .any(|system| system.id() == cluster);
    if edge {
        [Some(key.entity()), Some(key.item())]
    } else if cluster < RESERVED_CLUSTERS || cluster == SystemCluster::Directory.id() {
        [Some(key.entity()), None]
    } else {
        [None, None]
    }
}
