//! Read an authored prefix without settling the derived graph. Only the
//! immutable base pair survives as an index dependency. Source reads survive
//! even if a subsequent write or rollback erases this entire prefix.
use std::cell::RefCell;
use std::collections::BTreeSet;

use super::{authorized::admit_writes, probes::IndexProbe, Tx};
use crate::constraints::{owner_of, FloorEdits};
use crate::indexes::{Contribution, GroupEdit};
use crate::rows::{
    aspect_key, directory_key, locate, out_range, presence_key, DirectoryRow, Edge, RowKey,
    PRESENCE, RESERVED_CLUSTERS,
};
use crate::schema::{contribution, IndexDecl, InvariantInput, Schema};
use crate::Error;
use worth_authz::{Ability, Audience, Authorizer, Disclosure, RowRef, RowShape};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::GraphBreach;

struct Subject {
    id: EntityId,
    old: Option<DirectoryRow>,
    new: Option<DirectoryRow>,
}

// Stop at the first undisclosed class. Neither the parent identity nor the
// number of hidden classes is part of the caller's write request.
fn unreadable(actor: Audience) -> Error {
    worth_authz::Error::RowsOutOfReach {
        ability: Ability::Read,
        branch: actor.branch(),
        unreachable: 1,
    }
    .into()
}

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
        let (slot, plan) = Projection::installed(&self.schema, aspect)?;
        if owner.table() != plan.owner {
            return Err(Error::Schema("wrong group owner"));
        }
        self.admit_group_owner(owner)?;
        let changes = plan.changes(self, Purpose::Read(owner, bucket))?;
        let seen = self.group_base(slot, aspect, owner, bucket)?;
        if changes.is_empty() {
            return Ok(seen);
        }
        self.indexes
            .prefix_total(&self.schema, slot, (owner, bucket), changes)
    }

    /// Authorize *every* touched class before any measured verdict. This
    /// includes attempted equal writes that disappear from effective changes.
    pub(super) fn floor_edits(&mut self) -> Result<FloorEdits, Error> {
        let mut edits = FloorEdits::new();
        for rule in self.schema.clone().invariants() {
            if let InvariantInput::Nonnegative(aspect) = rule.input {
                let (_, plan) = Projection::installed(&self.schema, aspect)?;
                edits.insert(aspect, plan.changes(self, Purpose::Floor)?);
            }
        }
        Ok(edits)
    }

    fn admit_floor(&mut self, via: u32, subjects: &[Subject]) -> Result<(), Error> {
        if subjects.is_empty() {
            return Ok(());
        }
        let actor = if self.actor.is_some() {
            let actor = self.group_audience()?;
            self.decide_required()?;
            let mut writes = BTreeSet::new();
            for subject in subjects {
                for at in subject.old.into_iter().chain(subject.new) {
                    writes.insert(RowRef::new(subject.id, at.scope));
                }
            }
            admit_writes(self, actor, &Vec::from_iter(writes), &[])?;
            actor
        } else if let Some(mover) = self.governed.mover {
            mover
        } else {
            return Ok(());
        };
        // Follow actual class edges before comparing a possibly guessed
        // owner field with them. A deletion has only a committed edge.
        let mut owners = BTreeSet::new();
        for subject in subjects {
            let range = out_range(subject.id, via);
            if subject.old.is_some() {
                self.rows.scan_committed(&range, |key, _| {
                    owners.insert(key.item());
                })?;
            }
            if subject.new.is_some() {
                self.rows.scan(&range, |key, _| {
                    owners.insert(key.item());
                })?;
            }
        }
        let mut destinations = Vec::new();
        for owner in owners {
            let old = self.committed_placement(owner)?;
            let new = locate(&mut self.rows, owner)?;
            if old.is_none() && self.transition == crate::lifecycle::Transition::Commit {
                // Only an action's own birth may rely on creation authority.
                let at = new.ok_or_else(|| unreadable(actor))?;
                admit_writes(self, actor, &[RowRef::new(owner, at.scope)], &[])?;
                continue;
            }
            if self.transition != crate::lifecycle::Transition::Commit
                && let Some(at) = new
            {
                destinations.push(RowRef::new(owner, at.scope));
            }
            let rows: Vec<_> = old
                .into_iter()
                .chain(new)
                .map(|at| RowRef::new(owner, at.scope))
                .collect();
            let mut reader = super::FieldReader {
                committed: false,
                prefix: None,
                audience: actor,
                schema: &self.schema,
                rows: &mut self.rows,
                home: &mut self.home,
            };
            if rows.is_empty() || !reader.decide_rows(&rows)?.into_iter().all(|v| v) {
                return Err(unreadable(actor));
            }
        }
        if !destinations.is_empty() {
            self.read_landed_classes(actor, &destinations)?;
        }
        Ok(())
    }

    // A movement may remove the very relation that made a class readable.
    // Candidate visibility can only narrow the committed decision above.
    fn read_landed_classes(&mut self, actor: Audience, owners: &[RowRef]) -> Result<(), Error> {
        let rows = RefCell::new(self.rows.fork());
        let policy = self.schema.policy().clone();
        let result = self.with_facts(|facts| {
            let landed = facts.with_branch(&rows);
            let decision = (|| {
                let reader = Disclosure::at_head(Authorizer::new(&landed, &policy).access(actor)?);
                for &owner in owners {
                    if !reader.row(owner, &RowShape::new([]))?.is_visible() {
                        return Err(unreadable(actor));
                    }
                }
                Ok(())
            })();
            landed.settle().and(decision)
        });
        self.rows.adopt(rows.into_inner().into_reads());
        result?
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

enum Purpose {
    Read(EntityId, i64),
    Floor,
}

impl Projection {
    fn installed(schema: &Schema, aspect: SchemaAspectId) -> Result<(usize, Self), Error> {
        let slot = schema.group_slot(aspect)?;
        let Some(IndexDecl::GroupSum { sources, .. }) = schema.indexes().get(slot) else {
            return Err(Error::Schema("expected group index"));
        };
        let table = schema.aspect(aspect)?.table();
        let class = schema
            .classes()
            .child(table)
            .ok_or(Error::Schema("group class"))?;
        Ok((
            slot,
            Self {
                table,
                owner: class.owner,
                via: class.via,
                sources: *sources,
            },
        ))
    }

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

    fn changes(&self, tx: &mut Tx, purpose: Purpose) -> Result<Vec<GroupEdit>, Error> {
        let ids: BTreeSet<_> = tx
            .rows
            .written()
            .into_iter()
            .filter_map(|key| self.affected(key))
            .collect();
        let mut subjects = Vec::with_capacity(ids.len());
        for id in ids {
            subjects.push(Subject {
                id,
                old: tx.committed_placement(id)?,
                new: locate(&mut tx.rows, id)?,
            });
        }
        if let Purpose::Floor = purpose {
            tx.admit_floor(self.via, &subjects)?;
        }
        let mut changes = Vec::new();
        for Subject { id, old, new } in subjects {
            let before = old.map(|at| self.project(tx, id, at, true)).transpose()?;
            let after = new.map(|at| self.project(tx, id, at, false)).transpose()?;
            let pair = match purpose {
                Purpose::Read(owner, bucket) => {
                    let matches = |((o, b, _), _): &Contribution| (*o, *b) == (owner, bucket);
                    // A staged link cannot disclose an invisible original child.
                    if let Some(((prior, _, _), _)) = before
                        && prior != owner
                        && after.as_ref().is_some_and(matches)
                        && !tx.visible(id)?
                    {
                        return Err(Error::UnknownEntity(id));
                    }
                    (before.filter(matches), after.filter(matches))
                }
                Purpose::Floor => (before, after),
            };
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
            let mut targets = Vec::new();
            tx.rows
                .scan_committed(&out_range(id, self.via), |key, _| targets.push(key.item()))?;
            if targets != [owner] {
                return Err(Error::Law {
                    law: GraphBreach::SamePartition,
                    entity: id,
                });
            }
        } else if owner_of(&mut tx.rows, id, self.via, at)? != owner {
            return Err(Error::Law {
                law: GraphBreach::SamePartition,
                entity: id,
            });
        }
        Ok(((owner, bucket, id), amount))
    }
}
