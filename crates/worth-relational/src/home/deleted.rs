//! Entities a merge deletes. A merge writes rows, never an entity's delete,
//! so whatever that delete would have taken with it is settled here, on
//! the merged draft, whichever keys the caller merged: a derived output or
//! presence row of the dead entity goes; an authored row, an edge (owned
//! by both its endpoints) or a live name that one side still gives it is a
//! [`ConflictKind::ModifyDelete`] on that row, resolved only by choosing a
//! side that lacks it, which removes it (an edge's two halves together).

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, SchemaAspectId};

use crate::constraints::{all_edges, directory_key, locate, Edge, Placement};
use crate::git::{settle_dead_holder, ConflictKind, MergeConflict, MergeSides, Resolutions, Side};
use crate::naming::{NameHolder, RelationEdge};
use crate::rows::{Draft, RowKey, Scope, SystemCluster, PRESENCE, RESERVED_CLUSTERS};
use crate::Error;

/// What settling a merge's deleted entities reads.
pub(super) struct Deletions<'a> {
    pub(super) sides: &'a MergeSides<'a>,
    pub(super) derived: &'a BTreeSet<SchemaAspectId>,
    pub(super) resolutions: &'a Resolutions,
    pub(super) clock: u64,
}

/// The rows settling removed, and the conflicts it found.
pub(super) type Settled = (Vec<RowKey>, Vec<MergeConflict>);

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
        let (mut removed, mut conflicts, mut edges) = (Vec::new(), Vec::new(), BTreeSet::new());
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
                    if edges.insert(edge) && self.removable(&key, conflicted, &mut conflicts)? {
                        edge.delete(rows)?;
                        removed.push(key);
                        let relation = RelationEdge::new(edge.kind, edge.from, edge.to);
                        conflicts.extend(self.name(rows, NameHolder::Relation(relation))?);
                    }
                } else if key.aspect() == PRESENCE
                    || self.derived.contains(&key.aspect())
                    || self.removable(&key, conflicted, &mut conflicts)?
                {
                    rows.delete(key)?;
                    removed.push(key);
                }
            }
            conflicts.extend(self.name(rows, NameHolder::Entity(entity))?);
        }
        Ok((removed, conflicts))
    }

    /// Whether `key`, which one side gives a dead entity, leaves: only when
    /// the caller chose a side that lacks it; otherwise it is a conflict.
    fn removable(
        &self,
        key: &RowKey,
        conflicted: &BTreeSet<RowKey>,
        conflicts: &mut Vec<MergeConflict>,
    ) -> Result<bool, Error> {
        if conflicted.contains(key) {
            return Ok(false);
        }
        let absent = match self.resolutions.choice(key) {
            Some(Side::Target) => self.sides.target.get(key)?.is_none(),
            Some(Side::Source) => self.sides.source.get(key)?.is_none(),
            None => false,
        };
        if !absent {
            conflicts.push(MergeConflict {
                key: *key,
                kind: ConflictKind::ModifyDelete,
            });
        }
        Ok(absent)
    }

    fn name(&self, rows: &mut Draft, holder: NameHolder) -> Result<Option<MergeConflict>, Error> {
        let sides = (self.sides.target, self.sides.source);
        settle_dead_holder(rows, sides, holder, self.resolutions, self.clock)
    }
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
