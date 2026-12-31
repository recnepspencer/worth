//! Read an authored prefix without settling the derived graph. Only the
//! immutable base pair survives as an index dependency. Source reads survive
//! even if a subsequent write or rollback erases this entire prefix.
use std::cell::RefCell;
use std::collections::BTreeSet;

use super::authorized::{admit_scope_write, admit_writes, CommittedRowRef};
use super::tx::TxAuthority;
use super::{probes::IndexProbe, Tx};
use crate::constraints::{owner_of, FloorEdits};
use crate::indexes::{key_bytes, Contribution, GroupEdit, IndexSet};
use crate::rows::{
    aspect_key, directory_key, locate, out_range, presence_key, DirectoryRow, Edge, RowKey,
    PRESENCE, RESERVED_CLUSTERS,
};
use crate::schema::{Group, InvariantInput, Schema};
use crate::Error;
use worth_authz::{Audience, Authorizer, Disclosure, RowRef, RowShape};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::GraphBreach;

struct Subject {
    id: EntityId,
    old: Option<DirectoryRow>,
    new: Option<DirectoryRow>,
}

struct Projection {
    table: TableId,
    owner: TableId,
    via: u32,
    sources: Vec<SchemaAspectId>,
}

impl Tx {
    /// The authenticated owner's whole bucket, including pending writes.
    /// Every successful read, including an empty one, fences publication.
    pub fn group_total(
        &mut self,
        aspect: SchemaAspectId,
        owner: EntityId,
        keys: &[worth_value::Value],
    ) -> Result<(u64, i128), Error> {
        let (slot, plan) = Projection::installed(&self.schema, aspect)?;
        if owner.table() != plan.owner {
            return Err(Error::Schema("wrong group owner"));
        }
        self.admit_group_owner(owner, &plan.sources)?;
        if keys.len() != self.schema.reduction(aspect)?.keys {
            return Err(Error::Schema("wrong group key width"));
        }
        let group = (owner, key_bytes(keys)?);
        let changes = plan.changes(self, Some(&group))?;
        let probes = self.probes.get_mut();
        let prior = probes
            .iter()
            .filter_map(|p| p.group_seen(aspect))
            .find(|(key, _)| *key == &group);
        let seen = if let Some((_, seen)) = prior {
            seen
        } else {
            let seen = self.indexes.group_total(&self.schema, slot, &group)?;
            probes.push(IndexProbe::Group {
                aspect,
                group: group.clone(),
                seen,
            });
            seen
        };
        if changes.is_empty() {
            return Ok(seen);
        }
        self.indexes.group_prefix(&self.schema, slot, changes)?(&group)
    }

    /// Authorize *every* touched class before any measured verdict. This
    /// includes attempted equal writes that disappear from effective changes.
    pub(super) fn floor_edits(&mut self) -> Result<FloorEdits, Error> {
        let mut edits = FloorEdits::new();
        for rule in self.schema.clone().invariants() {
            if let InvariantInput::Nonnegative(aspect) = rule.input {
                let (_, plan) = Projection::installed(&self.schema, aspect)?;
                edits.insert(aspect, plan.changes(self, None)?);
            }
        }
        Ok(edits)
    }

    fn admit_floor(&mut self, via: u32, subjects: &[Subject]) -> Result<(), Error> {
        if subjects.is_empty() {
            return Ok(());
        }
        let actor = match self.authority {
            TxAuthority::Principal(_) => self.admit_class_writes(subjects)?,
            TxAuthority::MergeMovement(mover) => mover,
            TxAuthority::SystemHome | TxAuthority::ObservedTransition(_) => return Ok(()),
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
                let at = new.ok_or_else(|| crate::constraints::unreadable(actor.branch()))?;
                admit_scope_write(self, actor, at.scope)?;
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
                return Err(crate::constraints::unreadable(actor.branch()));
            }
        }
        if !destinations.is_empty() {
            self.read_landed_classes(actor, &destinations)?;
        }
        Ok(())
    }

    /// Every class row the action touches, where it was and where it
    /// lands, must be writable by the actor before any measured verdict.
    fn admit_class_writes(&mut self, subjects: &[Subject]) -> Result<Audience, Error> {
        let actor = self.group_audience()?;
        self.decide_required()?;
        let mut writes = BTreeSet::new();
        for subject in subjects {
            match CommittedRowRef::committed(&mut self.rows, subject.id)? {
                Some(row) => {
                    writes.extend(
                        subject
                            .old
                            .into_iter()
                            .chain(subject.new)
                            .map(|at| row.in_scope(at.scope)),
                    );
                }
                // The action's own birth has no identity to judge yet.
                None => {
                    if let Some(at) = subject.new {
                        admit_scope_write(self, actor, at.scope)?;
                    }
                }
            }
        }
        admit_writes(self, actor, &Vec::from_iter(writes), &[])?;
        Ok(actor)
    }

    // A movement may remove the very relation that made a class readable.
    // Candidate visibility can only narrow the committed decision above.
    fn read_landed_classes(&mut self, actor: Audience, owners: &[RowRef]) -> Result<(), Error> {
        let rows = RefCell::new(self.rows.fork());
        let policy = self.schema.policy().clone();
        let result = self.with_auth_facts(|facts| {
            let landed = facts.with_branch(&rows);
            let decision = (|| {
                let reader = Disclosure::at_head(Authorizer::new(&landed, &policy).access(actor)?);
                for &owner in owners {
                    if !reader.row(owner, &RowShape::new([]))?.is_visible() {
                        return Err(crate::constraints::unreadable(actor.branch()));
                    }
                }
                Ok(())
            })();
            landed.settle().and(decision)
        });
        self.rows.adopt(rows.into_inner().into_reads());
        result?
    }

    fn admit_group_owner(
        &mut self,
        owner: EntityId,
        sources: &[SchemaAspectId],
    ) -> Result<(), Error> {
        let actor = self.group_audience()?;
        let old = self.committed_placement(owner)?;
        let at = locate(&mut self.rows, owner)?.ok_or(Error::UnknownEntity(owner))?;
        if old.is_none() {
            // A negative base lookup alone conveys no authority. Require a
            // real placement and the same scope write proof as creation.
            admit_scope_write(self, actor, at.scope)?;
        }
        if !self.rows.contains(&presence_key(at, owner))? {
            return Err(Error::UnknownEntity(owner));
        }
        let schema = self.schema.clone();
        self.with_auth_facts(|facts| {
            let rights =
                Disclosure::at_head(Authorizer::new(facts, schema.policy()).access(actor)?);
            for placement in old
                .filter(|prior| prior.scope != at.scope)
                .into_iter()
                .chain([at])
            {
                let row = RowRef::new(owner, placement.scope);
                if !rights.row(row, &RowShape::new([]))?.is_visible() {
                    return Err(Error::UnknownEntity(owner));
                }
                if !schema.observes_sources(&rights, row, sources)? {
                    return Err(Error::ReductionWithheld);
                }
            }
            Ok(())
        })?
    }
}

impl Projection {
    fn installed(schema: &Schema, aspect: SchemaAspectId) -> Result<(usize, Self), Error> {
        let slot = schema.group_slot(aspect)?;
        let sources = schema.reduction(aspect)?.signed_sources()?.to_vec();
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
                sources,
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

    /// A read selects one group. A floor admits every affected class first.
    fn changes(&self, tx: &mut Tx, group: Option<&Group>) -> Result<Vec<GroupEdit>, Error> {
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
        if group.is_none() {
            tx.admit_floor(self.via, &subjects)?;
        }
        let mut changes = Vec::new();
        for Subject { id, old, new } in subjects {
            let before = old.map(|at| self.project(tx, id, at, true)).transpose()?;
            let after = new.map(|at| self.project(tx, id, at, false)).transpose()?;
            let prior = before.as_ref().map(|((owner, _, _), _)| *owner);
            let Some(edit) = IndexSet::project_group((before, after), group) else {
                continue;
            };
            // A staged link cannot disclose an invisible original child.
            if let Some((owner, _)) = group
                && let Some(prior) = prior
                && prior != *owner
                && edit.1.is_some()
                && !tx.field_reader()?.visible(id)?
            {
                return Err(Error::UnknownEntity(id));
            }
            changes.push(edit);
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
        let ((owner, key), amount) = IndexSet::contribution(self.owner, &self.sources, |aspect| {
            read(aspect_key(at, id, aspect))
        })?;
        let matches = if base {
            // A deletion has no candidate edge left to read.
            let mut targets = Vec::new();
            tx.rows
                .scan_committed(&out_range(id, self.via), |key, _| targets.push(key.item()))?;
            targets == [owner]
        } else {
            owner_of(&mut tx.rows, id, self.via, at)? == owner
        };
        if !matches {
            return Err(Error::Law {
                law: GraphBreach::SamePartition,
                entity: id,
            });
        }
        Ok(((owner, key, id), amount))
    }
}
