//! Read an authored prefix without settling the derived graph. Only the
//! immutable base pair survives as an index dependency. Source reads survive
//! even if a subsequent write or rollback erases this entire prefix.
use std::collections::BTreeSet;

use super::{authorized::admit_writes, probes::IndexProbe, Tx};
use crate::constraints::owner_of;
use crate::indexes::{Contribution, GroupEdit};
use crate::rows::{
    aspect_key, directory_key, locate, out_range, presence_key, DirectoryRow, Edge, RowKey,
    PRESENCE, RESERVED_CLUSTERS,
};
use crate::schema::{contribution, IndexDecl};
use crate::Error;
use worth_authz::RowRef;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::GraphBreach;

struct Projection {
    table: TableId,
    owner: TableId,
    via: u32,
    sources: [SchemaAspectId; 3],
}

impl Tx {
    /// The authenticated owner's whole bucket, including pending writes.
    /// Every successful read, including an empty one, fences publication.
    pub fn group_total(
        &mut self,
        aspect: SchemaAspectId,
        owner: EntityId,
        bucket: i64,
    ) -> Result<(u64, i128), Error> {
        let slot = self.schema.group_slot(aspect)?;
        let Some(IndexDecl::GroupSum { sources, .. }) = self.schema.indexes().get(slot) else {
            return Err(Error::Schema("expected group index"));
        };
        let table = self.schema.aspect(aspect)?.table();
        let class = self
            .schema
            .classes()
            .child(table)
            .filter(|c| c.owner == owner.table())
            .ok_or(Error::Schema("wrong group owner"))?;
        let plan = Projection {
            table,
            owner: class.owner,
            via: class.via,
            sources: *sources,
        };
        self.admit_group_owner(owner)?;
        let changes = plan.changes(self, (owner, bucket))?;
        let seen = self.group_base(slot, aspect, owner, bucket)?;
        if changes.is_empty() {
            return Ok(seen);
        }
        self.indexes
            .prefix_total(&self.schema, slot, (owner, bucket), changes)
    }

    fn group_base(
        &mut self,
        slot: usize,
        aspect: SchemaAspectId,
        owner: EntityId,
        bucket: i64,
    ) -> Result<(u64, i128), Error> {
        let probes = self.probes.get_mut();
        for probe in probes.iter() {
            if let IndexProbe::Group {
                aspect: a,
                owner: o,
                bucket: b,
                seen,
            } = probe
                && (*a, *o, *b) == (aspect, owner, bucket)
            {
                return Ok(*seen);
            }
        }
        let seen = self
            .indexes
            .group_total(&self.schema, slot, (owner, bucket))?;
        probes.push(IndexProbe::Group {
            aspect,
            owner,
            bucket,
            seen,
        });
        Ok(seen)
    }

    fn admit_group_owner(&mut self, owner: EntityId) -> Result<(), Error> {
        let actor = self.group_audience()?;
        let old = self.committed_placement(owner)?;
        let at = locate(&mut self.rows, owner)?.ok_or(Error::UnknownEntity(owner))?;
        let destination = RowRef::new(owner, at.scope);
        if let Some(original) = old {
            let rows = [RowRef::new(owner, original.scope), destination];
            if !self
                .field_reader()?
                .decide_rows(&rows)?
                .into_iter()
                .all(|visible| visible)
            {
                return Err(Error::UnknownEntity(owner));
            }
        } else {
            // A negative base lookup alone conveys no authority. Require a
            // real placement and the same committed write proof as creation.
            admit_writes(self, actor, &[destination], &[])?;
        }
        if !self.rows.contains(&presence_key(at, owner))? {
            return Err(Error::UnknownEntity(owner));
        }
        Ok(())
    }
}

impl Projection {
    fn affected(&self, key: RowKey) -> Option<EntityId> {
        if let Some(edge) = Edge::from_out_row(&key) {
            return (edge.kind == self.via && edge.from.table() == self.table).then_some(edge.from);
        }
        let id = key.entity();
        (id.table() == self.table
            && (key == directory_key(id)
                || (key.cluster() < RESERVED_CLUSTERS
                    && (key.aspect() == PRESENCE || self.sources.contains(&key.aspect())))))
        .then_some(id)
    }

    fn changes(&self, tx: &mut Tx, group: (EntityId, i64)) -> Result<Vec<GroupEdit>, Error> {
        let matches = |((owner, bucket, _), _): &Contribution| (*owner, *bucket) == group;
        let subjects: BTreeSet<_> = tx
            .rows
            .written()
            .into_iter()
            .filter_map(|key| self.affected(key))
            .collect();
        let mut changes = Vec::new();
        for id in subjects {
            let old = tx.committed_placement(id)?;
            let new = locate(&mut tx.rows, id)?;
            let before = old.map(|at| self.project(tx, id, at, true)).transpose()?;
            let after = new.map(|at| self.project(tx, id, at, false)).transpose()?;
            // A staged link cannot disclose a contribution from another
            // owner unless the original child was visible on the base.
            if let Some(((prior, _, _), _)) = before
                && prior != group.0
                && after.as_ref().is_some_and(matches)
                && !tx.visible(id)?
            {
                return Err(Error::UnknownEntity(id));
            }
            let pair = (before.filter(matches), after.filter(matches));
            if pair.0 != pair.1 {
                changes.push(pair);
            }
        }
        Ok(changes)
    }

    fn project(
        &self,
        tx: &mut Tx,
        id: EntityId,
        at: DirectoryRow,
        base: bool,
    ) -> Result<Contribution, Error> {
        let mut read = |key| {
            if base {
                tx.rows.get_committed(&key)
            } else {
                tx.rows.get(&key)
            }
        };
        if read(presence_key(at, id))?.is_none() {
            return Err(Error::Corrupt("missing group member presence"));
        }
        let [a, b, c] = self.sources.map(|aspect| read(aspect_key(at, id, aspect)));
        let (owner, bucket, amount) =
            contribution(self.owner, [a?.as_deref(), b?.as_deref(), c?.as_deref()])
                .map_err(Error::Corrupt)?;
        if base {
            // A deletion has no candidate edge left to read.
            tx.rows.note_range_read(&out_range(id, self.via))?;
        } else if owner_of(&mut tx.rows, id, self.via, at)? != owner {
            return Err(Error::Law {
                law: GraphBreach::SamePartition,
                entity: id,
            });
        }
        Ok(((owner, bucket, id), amount))
    }
}
