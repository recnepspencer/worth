//! Which rows a settlement still holds. A row leaves its slot for good only
//! if nothing claims it before the settlement ends: readers lose it with the
//! wave, its authored links are swept last.
use super::boundary::Boundary;
use super::names::{continues, held, Departing, Pool};
use super::{links, source, Error, Local, Tx};
use crate::constraints::deletion_set;
use crate::kernel::record_departure;
use crate::naming::{
    held_record, Discriminator, EmittedOrigin, NameHolder, NameKind, OfEntity, SplitOrigin,
};
use crate::rows::{
    incident, locate, ownership, targets, DirectoryRow, KeptMerge, OwnershipRow, RowKey, StoredCell,
};
use crate::schema::PlannedName;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::InlineBytes;

/// A holder a plan can reuse. A sibling's named row also says which subject
/// it came from, since only the whole pool can confirm its lineage.
#[derive(Clone, Copy)]
pub(super) struct Candidate {
    pub(super) id: EntityId,
    pub(super) from: Option<EntityId>,
}

impl From<EntityId> for Candidate {
    fn from(id: EntityId) -> Self {
        Self { id, from: None }
    }
}

struct Sibling {
    reserved: bool,
    named: bool,
    continues: bool,
}

type Withdrawals = BTreeMap<EntityId, Vec<(RowKey, StoredCell)>>;

#[derive(Clone, Default)]
pub(in crate::commit) struct Pending {
    pub(in crate::commit) cohort: super::cohort::Cohort,
    pub(in crate::commit) outputs: BTreeSet<SchemaAspectId>,
    pub(in crate::commit) visits: u64,
    pub(super) pools: BTreeMap<(SchemaAspectId, EntityId), Pool>,
    pub(super) split_openings: BTreeMap<(SchemaAspectId, EntityId), BTreeSet<Local>>,
    /// Rows withdrawn by this wave, before the next index advance.
    pub(super) erasing: BTreeSet<EntityId>,
    /// Departures still awaiting their writer's sweep.
    pub(super) unclaimed: Withdrawals,
    /// These rows have left their populations. Only their authored links
    /// await an endpoint in another pool, which may depend on this writer.
    deferred: Withdrawals,
    /// A reclaimed endpoint can release its neighbors without being swept.
    reclaimed: BTreeSet<EntityId>,
    /// Slots whose row moved on before their own set omitted them.
    /// Only a tentative lender has a pending identity to take back.
    pub(super) lent: BTreeMap<(RowKey, Local), Option<EntityId>>,
    pub(super) settled: Settled,
    pub(super) transfers: super::transfers::Transfers,
}

/// The merge each row's slot last settled, kept while the row may return to
/// that slot.
pub(super) type Settled = BTreeMap<EntityId, Standing>;

#[derive(Clone)]
pub(super) struct Standing {
    at: RowKey,
    key: InlineBytes,
    pub(super) merge: KeptMerge,
}

/// The key of the slot at `at`, noting the merge that stands there.
pub(super) fn slot_key(
    at: RowKey,
    cell: &StoredCell,
    settled: &mut Settled,
) -> Result<Local, Error> {
    let OwnershipRow {
        key,
        settled: merge,
        ..
    } = OwnershipRow::decode(cell)?;
    let local = (at.item().table().get(), key.clone());
    settled.extend(merge.map(|merge| (at.item(), Standing { at, key, merge })));
    Ok(local)
}

impl Pending {
    /// One entry per writer, independent of the number of owners or rows.
    pub(in crate::commit) fn unfinished(&self) -> impl Iterator<Item = SchemaAspectId> + '_ {
        self.outputs.iter().copied()
    }

    fn withdrawn(&self, id: &EntityId) -> bool {
        self.unclaimed.contains_key(id) || self.deferred.contains_key(id)
    }

    pub(super) fn awaits_sweep(&self, schema: &crate::Schema, output: SchemaAspectId) -> bool {
        schema.producer(output).is_some_and(|(_, d)| {
            d.emits.iter().any(|&table| {
                self.unclaimed
                    .range(EntityId::new(table, 0, 0)..)
                    .next()
                    .is_some_and(|(id, _)| id.table() == table)
            })
        })
    }

    /// Gives `child` the slot `local` of `writer`; its name is yet to settle.
    pub(super) fn hold(
        &mut self,
        tx: &mut Tx,
        writer: RowKey,
        local: &Local,
        child: EntityId,
    ) -> Result<(), Error> {
        let (at, key) = (writer.with_item(child), local.1.clone());
        // A row back in its slot still stands for what it settled there.
        let stood = self.settled.remove(&child);
        let stood = stood.filter(|stood| (stood.at, &stood.key) == (at, &key));
        let settled = stood.as_ref().map(|stood| stood.merge.clone());
        self.settled.extend(stood.map(|stood| (child, stood)));
        tx.rows.put(
            at,
            OwnershipRow {
                key,
                settled,
                keyed: Default::default(),
            }
            .cell(),
        )
    }

    pub(super) fn unclaimed_slot(
        &self,
        rows: &BTreeMap<EntityId, EntityId>,
        subject: EntityId,
    ) -> Option<EntityId> {
        rows.get(&subject).filter(|id| self.withdrawn(id)).copied()
    }

    pub(super) fn departing_keeper(
        &self,
        writer: RowKey,
        owner: EntityId,
        prior: &Local,
    ) -> Option<EntityId> {
        let pool = self.pools.get(&(writer.aspect(), owner))?;
        self.unclaimed_slot(pool.departing.get(prior)?, writer.entity())
    }

    /// A key shared by siblings conveys no authority over a live name.
    /// Both a released slot and a loan must use the same lineage evidence.
    /// A declared parent that has left so far can still return, so only
    /// `judge_transfers` decides on departures.
    fn sibling(
        &self,
        tx: &mut Tx,
        pool: (SchemaAspectId, EntityId),
        child: EntityId,
        local: &Local,
        plan: Option<&PlannedName<crate::naming::NameSpec>>,
    ) -> Result<Sibling, Error> {
        let held = held_record(&mut tx.rows, NameHolder::Entity(child))?;
        let continues = if let (Some(record), Some(plan)) = (&held, plan) {
            // A sibling's slot supplies no implicit parent identity. Check
            // the recorded mint.
            let restates = |matches: bool| {
                matches
                    && record.owner == Some(pool.1)
                    && record.verifies(OfEntity::TAG, record.name)
            };
            match plan {
                PlannedName::Split(parent, side) => restates(
                    record.discriminator == Discriminator::Typed(side.clone())
                        && record.split_origin()
                            == Some(&SplitOrigin {
                                output: pool.0,
                                parent: parent.clone(),
                            }),
                ),
                PlannedName::Merge(keys) => restates(matches!(&record.origin,
                    Some(EmittedOrigin::Merge(origin)) if origin.output == pool.0
                        && origin.parents.keys().eq(&record.parents)
                        && origin.parents.len() == keys.len()
                        && origin.parents.values().all(|key| keys.contains(key))
                )),
                PlannedName::Birth(_) | PlannedName::MergeKeeping(..) | PlannedName::Retire => {
                    let merge = self.settled.get(&child).map(|s| &s.merge);
                    continues(tx, record.name, local, plan, merge)?
                }
            }
        } else {
            false
        };
        let reserved = self.cohort.reserved.contains(&child)
            || self
                .pools
                .get(&pool)
                .is_some_and(|p| p.reservations.contains(child));
        Ok(Sibling {
            reserved,
            named: held.is_some(),
            continues,
        })
    }

    pub(super) fn loan(
        &self,
        tx: &mut Tx,
        pool: (SchemaAspectId, EntityId),
        child: EntityId,
        local: &Local,
        plan: Option<&PlannedName<crate::naming::NameSpec>>,
    ) -> Result<Option<Candidate>, Error> {
        let s = self.sibling(tx, pool, child, local, plan)?;
        if !crate::kernel::ranked_loan(s.reserved, s.named, s.continues) {
            return Ok(None);
        }
        let lender = source(tx, child)?.ok_or(Error::Corrupt("missing emitted row source"))?;
        let from = s.named.then_some(lender.subject);
        Ok(Some(Candidate { id: child, from }))
    }

    /// A writer can reclaim its own slot after omitting it for one wave.
    /// Only owner-addressed keys may move between subjects.
    pub(super) fn left(
        &self,
        tx: &mut Tx,
        (writer, owner): (RowKey, EntityId),
        local: &Local,
        plan: Option<&PlannedName<crate::naming::NameSpec>>,
        departures: Option<&Departing>,
    ) -> Result<Option<Candidate>, Error> {
        let pool = (writer.aspect(), owner);
        let departures = departures.or_else(|| self.pools.get(&pool).map(|p| &p.departing));
        let Some(prior) = departures.and_then(|rows| rows.get(local)) else {
            return Ok(None);
        };
        if prior.contains_key(&writer.entity()) {
            let Some(child) = self.unclaimed_slot(prior, writer.entity()) else {
                return Ok(None);
            };
            if let (Some(plan), Some(name)) = (plan, held(tx, child)?) {
                let merge = self.settled.get(&child).map(|s| &s.merge);
                if !continues(tx, name, local, plan, merge)? {
                    return Ok(None);
                }
            }
            return Ok(Some(child.into()));
        }
        if tx.schema.address(worth_id::TableId::new(local.0)).is_some() {
            for (&from, &child) in prior {
                let s = self.sibling(tx, pool, child, local, plan)?;
                if crate::kernel::sibling_handoff(
                    self.withdrawn(&child),
                    s.reserved,
                    s.named,
                    s.continues,
                ) {
                    let from = s.named.then_some(from);
                    return Ok(Some(Candidate { id: child, from }));
                }
            }
        }
        Ok(None)
    }

    /// Whether a split or merge at an empty slot takes over a named row, by
    /// the same choice its claim makes. Like a standing row, that one
    /// carries its lineage and consumes no parent. Only `judge_transfers`
    /// can still decide otherwise.
    pub(super) fn keeps(
        &self,
        tx: &mut Tx,
        (writer, owner): (RowKey, EntityId),
        local: &Local,
        plan: &PlannedName,
        lender: Option<EntityId>,
    ) -> Result<bool, Error> {
        let plan = match plan {
            PlannedName::Split(parent, side) => PlannedName::Split(parent.clone(), side.clone()),
            PlannedName::Merge(keys) => PlannedName::Merge(keys.clone()),
            PlannedName::Birth(_) | PlannedName::MergeKeeping(..) | PlannedName::Retire => {
                return Ok(false)
            }
        };
        if tx.imported.slot(writer, local).is_some() {
            return Ok(false);
        }
        let mut kept = self.left(tx, (writer, owner), local, Some(&plan), None)?;
        if let (None, Some(lender)) = (kept, lender) {
            kept = self.loan(tx, (writer.aspect(), owner), lender, local, Some(&plan))?;
        }
        Ok(match kept {
            Some(row) => held(tx, row.id)?.is_some(),
            None => false,
        })
    }

    /// A superseded writer withdraws its own claims, including any
    /// currently lent to other writers. Re-resolve the whole new plan.
    pub(super) fn withdraw_restored(
        &mut self,
        tx: &mut Tx,
        (writer, owner): (RowKey, EntityId),
        held: &mut super::Owned,
    ) -> Result<(), Error> {
        let Some(pool) = self.pools.get_mut(&(writer.aspect(), owner)) else {
            return Ok(());
        };
        let claims = &mut pool.reservations;
        for (_, loan) in self
            .lent
            .extract_if(.., |(from, _), loan| *from == writer && loan.is_some())
        {
            if let Some(child) = loan {
                claims.release(child, writer.entity())?;
            }
        }
        let slots: Vec<_> = held
            .extract_if(.., |_, child| claims.contains(*child))
            .collect();
        for (local, id) in slots {
            self.depart(tx, writer, local, id)?;
        }
        Ok(())
    }

    pub(super) fn cancel_loans(&mut self, writer: RowKey) -> Result<(), Error> {
        for (_, loan) in self.lent.extract_if(.., |(from, _), _| *from == writer) {
            let Some(id) = loan else { continue };
            for (&(output, _), pool) in &mut self.pools {
                if output == writer.aspect() {
                    // Retraction also cancels slots still physically on loan.
                    pool.plans.remove(&writer.entity());
                }
                pool.reservations.release(id, writer.entity())?;
            }
        }
        Ok(())
    }

    /// Makes `child` a row of `writer` again, wherever it was.
    pub(super) fn claim(
        &mut self,
        tx: &mut Tx,
        (writer, owner): (RowKey, EntityId),
        child: EntityId,
        place: DirectoryRow,
    ) -> Result<(), Error> {
        let unclaimed = self
            .unclaimed
            .remove(&child)
            .or_else(|| self.deferred.remove(&child));
        if unclaimed.is_some() && !self.deferred.is_empty() {
            self.reclaimed.insert(child);
        }
        if locate(&mut tx.rows, child)?.is_none() {
            tx.rows.place(child, None, place)
        } else if unclaimed.is_some() {
            Ok(())
        } else {
            self.borrow(tx, (writer.aspect(), owner), child)
        }
    }

    /// Takes a placed row from a slot that must still omit it.
    fn borrow(
        &mut self,
        tx: &mut Tx,
        (output, owner): (SchemaAspectId, EntityId),
        child: EntityId,
    ) -> Result<(), Error> {
        let source = source(tx, child)?.ok_or(Error::Corrupt("missing emitted row source"))?;
        let writer = ownership(source.subject, output);
        let at = writer.with_item(child);
        let slot = tx.rows.get(&at)?;
        let slot = slot.ok_or(Error::Corrupt("missing emitted owner"))?;
        let local = slot_key(at, &slot, &mut self.settled)?;
        let pending = self
            .pools
            .get(&(output, owner))
            .is_some_and(|pool| pool.reservations.contains(child));
        self.lent
            .insert((writer, local.clone()), pending.then_some(child));
        if pending {
            // Only the placement moves. The lender and its other slots
            // still participate in settlement until its next complete set.
            return tx.rows.delete(at);
        }
        self.depart(tx, writer, local, child)?;
        self.unclaimed.remove(&child);
        Ok(())
    }

    /// Whether `entity` goes with an unclaimed row.
    pub(in crate::commit) fn leaving(
        &self,
        tx: &mut Tx,
        mut entity: EntityId,
    ) -> Result<bool, Error> {
        if self.unclaimed.is_empty() && self.deferred.is_empty() {
            return Ok(false);
        }
        while !self.withdrawn(&entity) {
            match source(tx, entity)? {
                Some(source) => entity = source.subject,
                None => return Ok(false),
            }
        }
        Ok(true)
    }

    /// Frees the slot of `child` and keeps the row to claim again. Reads the
    /// owner from the child, as its subject may be gone already.
    pub(super) fn depart(
        &mut self,
        tx: &mut Tx,
        writer: RowKey,
        local: Local,
        child: EntityId,
    ) -> Result<(), Error> {
        let subject = writer.entity();
        let owner = match tx.schema.classes().child(child.table()) {
            Some(class) => targets(&mut tx.rows, child, class.via)?.first().copied(),
            None => None,
        };
        let key = (writer.aspect(), owner.unwrap_or(subject));
        // The row inherited its rank from the subject, which may be gone.
        let rank = source(tx, child)?
            .and_then(|s| s.rank)
            .map_or(0, |r| r.rank);
        let at = writer.with_item(child);
        let has_live_name = held(tx, child)?.is_some();
        let was_committed = tx.rows.get_committed(&at)?.is_some();
        self.outputs.insert(writer.aspect());
        let lender = self.transfers.release(key, subject, (&local, child));
        let pool = self.pools.entry(key).or_default();
        pool.reservations.release(child, subject)?;
        // A completed wave consumed its plan, even for an unnamed row.
        // Take only this slot so sibling withdrawals still see their plans.
        let pending = if let Some(set) = pool.plans.get_mut(&subject) {
            set.plans.remove(&local);
            let pending = set.rows.remove(&local);
            if set.rows.is_empty() && !self.lent.contains_key(&(writer, local.clone())) {
                pool.plans.remove(&subject);
            }
            pending
        } else {
            None
        };
        let settled_earlier = pending != Some(child);
        pool.ranks.insert(subject, rank);
        if let Some(lender) = lender {
            // The holder goes back to the slot it was transferred from,
            // which may still list it.
            let rows = pool.departing.entry(local).or_default();
            if !rows.values().any(|&id| id == child) {
                rows.insert(lender, child);
            }
        } else if record_departure(has_live_name, was_committed, settled_earlier) {
            (pool.departing.entry(local).or_default()).insert(subject, child);
        } else {
            pool.tentative.insert((child, subject));
        }
        if let Some(aspect) = tx.schema.address(child.table()).and_then(|k| k.digest)
            && let Some(at) = locate(&mut tx.rows, child)?
        {
            self.cohort.claims.remove(&child);
            let key = crate::rows::aspect_key(at, child, aspect);
            let before = tx.rows.get(&key)?;
            crate::constraints::reclaim(
                &tx.schema,
                &mut tx.rows,
                child,
                at,
                aspect,
                (before.as_ref(), None),
            )?;
            tx.rows.delete(key)?;
        }
        self.erasing.insert(child);
        self.unclaimed.insert(child, Vec::new());
        tx.rows.delete(at)
    }

    pub(in crate::commit) fn has_unclaimed(&self) -> bool {
        !self.unclaimed.is_empty()
    }

    /// Sweep authored links only for final departures. Keep reclaimable
    /// rows and their linked neighbors together until the pool settles.
    pub(in crate::commit) fn sweep(
        &mut self,
        tx: &mut Tx,
        boundary: &Boundary,
    ) -> Result<(), Error> {
        if self.unclaimed.is_empty() && self.deferred.is_empty() {
            return Ok(());
        }
        // Take only rows of closing writers. Other groups can have large
        // numbers of pending withdrawals and still be many waves away.
        let mut gone = BTreeMap::new();
        for &output in &self.outputs {
            if !boundary.includes(output) {
                continue;
            }
            let Some((_, d)) = tx.schema.producer(output) else {
                continue;
            };
            for &table in &d.emits {
                let rows = EntityId::new(table, 0, 0)..=EntityId::new(table, u64::MAX, u32::MAX);
                gone.extend(self.unclaimed.extract_if(rows, |_, _| true));
            }
        }
        for key in &boundary.running {
            if let Some(pool) = self.pools.get(key) {
                let departing = pool.departing.values().flat_map(BTreeMap::values);
                for child in departing.chain(pool.tentative.iter().map(|(id, _)| id)) {
                    self.unclaimed.extend(gone.remove_entry(child));
                }
            }
        }
        let anonymous = |tx: &Tx, kind| {
            let decl = tx.schema.relation(kind).ok();
            decl.is_none_or(|d| d.identified().is_none())
        };
        // Revisit only the components touched by a release. A final sweep
        // has no unfinished pools, including when their last rows returned.
        let mut pending = BTreeSet::new();
        let mut released = std::mem::take(&mut self.reclaimed);
        if self.unclaimed.is_empty() {
            gone.append(&mut self.deferred);
        } else {
            released.extend(gone.keys());
            while let Some(row) = released.pop_first() {
                self.visits += 1;
                for edge in incident(&mut tx.rows, row)? {
                    if !anonymous(tx, edge.kind) {
                        continue;
                    }
                    let other = if edge.from == row { edge.to } else { edge.from };
                    if let Some(stood) = self.deferred.remove(&other) {
                        gone.insert(other, stood);
                        released.insert(other);
                    } else if self.unclaimed.contains_key(&other) && gone.contains_key(&row) {
                        pending.insert(row);
                    }
                }
            }
        }
        // Only a connection to a still reclaimable row can defer cleanup.
        // Do not put those neighbors back in the writer's pending population.
        while let Some(row) = pending.pop_first() {
            let Some(stood) = gone.remove(&row) else {
                continue;
            };
            self.visits += 1;
            self.deferred.insert(row, stood);
            for edge in incident(&mut tx.rows, row)? {
                let other = if edge.from == row { edge.to } else { edge.from };
                if anonymous(tx, edge.kind) && gone.contains_key(&other) {
                    pending.insert(other);
                }
            }
        }
        self.visits += worth_id::usize_to_u64(gone.len());
        for &row in gone.keys() {
            links::follow(tx, row)?;
        }
        for &row in gone.keys() {
            for edge in incident(&mut tx.rows, row)? {
                if !anonymous(tx, edge.kind) {
                    continue;
                }
                if let Some(writer) = tx.schema.link_emitter(edge.kind) {
                    let (_, out) = tx
                        .schema
                        .link_anchor(tx.schema.relation(edge.kind)?, writer)?;
                    let anchor = if out { edge.from } else { edge.to };
                    if !crate::kernel::sweep_permits_unlink(false, gone.contains_key(&anchor)) {
                        continue;
                    }
                } else if !gone.contains_key(&edge.from) || !gone.contains_key(&edge.to) {
                    continue;
                }
                tx.drop_edge(edge)?;
            }
        }
        for &row in gone.keys() {
            let with = deletion_set(&tx.schema, &mut tx.rows, row, tx.previewer.as_ref());
            if with.is_err() {
                // A preview shows the refusal to whoever sees the row there,
                // which rests on every row it was emitted from.
                for (key, cell) in gone.values().flatten() {
                    tx.rows.put(*key, cell.clone())?;
                }
            }
            if with?.len() != 1 {
                return Err(Error::Schema(
                    "a producer cannot cascade into another table",
                ));
            }
            if !tx.unlink(row, false)?.is_empty() {
                return Err(Error::Schema(
                    "retraction would erase an identified relation",
                ));
            }
        }
        Ok(())
    }
}
