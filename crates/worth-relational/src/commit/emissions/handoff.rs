//! Which rows a settlement still holds. A row leaves its slot for good only
//! if nothing claims it before the settlement ends: readers lose it with the
//! wave, its authored links are swept last.
use super::boundary::Boundary;
use super::names::{continues, held, Departing, Pool};
use super::{links, source, Error, Local, Tx};
use crate::constraints::deletion_set;
use crate::rows::{
    incident, locate, ownership, targets, DirectoryRow, KeptMerge, OwnershipRow, RowKey, StoredCell,
};
use crate::schema::PlannedName;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::InlineBytes;

#[derive(Clone, Default)]
pub(in crate::commit) struct Pending {
    pub(super) outputs: BTreeSet<SchemaAspectId>,
    pub(in crate::commit) visits: u64,
    pub(super) pools: BTreeMap<(SchemaAspectId, EntityId), Pool>,
    /// Rows not named yet. One that departs again was never a prior.
    pub(super) fresh: BTreeSet<EntityId>,
    /// Rows withdrawn by this wave, before the next index advance.
    pub(super) erasing: BTreeSet<EntityId>,
    /// Departed rows and their placement and source records until swept.
    pub(super) unclaimed: BTreeMap<EntityId, Vec<(RowKey, StoredCell)>>,
    /// Slots whose row moved on before their own set omitted them.
    pub(super) lent: BTreeSet<(RowKey, Local)>,
    pub(super) settled: Settled,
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

    pub(super) fn has_withdrawals(&self, schema: &crate::Schema, output: SchemaAspectId) -> bool {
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
        self.fresh.insert(child);
        let (at, key) = (writer.with_item(child), local.1.clone());
        // A row back in its slot still stands for what it settled there.
        let stood = self.settled.remove(&child);
        let stood = stood.filter(|stood| (stood.at, &stood.key) == (at, &key));
        let settled = stood.as_ref().map(|stood| stood.merge.clone());
        self.settled.extend(stood.map(|stood| (child, stood)));
        tx.rows.put(at, OwnershipRow { key, settled }.cell())
    }

    /// The unclaimed row that last left the slot `local` of `writer`, if it
    /// may settle under `plan`: the slot was empty for some waves only.
    pub(super) fn left(
        &self,
        tx: &mut Tx,
        (writer, owner): (RowKey, EntityId),
        local: &Local,
        plan: Option<&PlannedName<crate::naming::NameSpec>>,
        departures: Option<&Departing>,
    ) -> Result<Option<EntityId>, Error> {
        let departures = departures.or_else(|| {
            self.pools
                .get(&(writer.aspect(), owner))
                .map(|p| &p.departing)
        });
        let left = departures.and_then(|rows| rows.get(local)?.get(&writer.entity()));
        let Some(&child) = left.filter(|id| self.unclaimed.contains_key(id)) else {
            return Ok(None);
        };
        Ok(match (plan, held(tx, child)?) {
            (Some(plan), Some(name)) => {
                let merge = self.settled.get(&child).map(|s| &s.merge);
                continues(tx, name, local, plan, merge)?.then_some(child)
            }
            _ => Some(child),
        })
    }

    /// Makes `child` a row of `writer` again, wherever it was.
    pub(super) fn claim(
        &mut self,
        tx: &mut Tx,
        writer: RowKey,
        child: EntityId,
        place: DirectoryRow,
    ) -> Result<(), Error> {
        let unclaimed = self.unclaimed.remove(&child);
        if locate(&mut tx.rows, child)?.is_none() {
            tx.rows.place(child, None, place)
        } else if unclaimed.is_some() {
            Ok(())
        } else {
            self.borrow(tx, writer.aspect(), child)
        }
    }

    /// Takes a placed row from a slot that must still omit it.
    fn borrow(
        &mut self,
        tx: &mut Tx,
        output: SchemaAspectId,
        child: EntityId,
    ) -> Result<(), Error> {
        let source = source(tx, child)?.ok_or(Error::Corrupt("missing emitted row source"))?;
        let writer = ownership(source.subject, output);
        let at = writer.with_item(child);
        let slot = tx.rows.get(&at)?;
        let slot = slot.ok_or(Error::Corrupt("missing emitted owner"))?;
        let local = slot_key(at, &slot, &mut self.settled)?;
        self.lent.insert((writer, local.clone()));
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
        while !self.unclaimed.is_empty() && !self.unclaimed.contains_key(&entity) {
            match source(tx, entity)? {
                Some(source) => entity = source.subject,
                None => return Ok(false),
            }
        }
        Ok(!self.unclaimed.is_empty())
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
        self.outputs.insert(writer.aspect());
        let pool = self.pools.entry(key).or_default();
        pool.plans.remove(&subject);
        pool.ranks.insert(subject, rank);
        if !self.fresh.remove(&child) {
            (pool.departing.entry(local).or_default()).insert(subject, child);
        }
        self.erasing.insert(child);
        self.unclaimed.insert(child, Vec::new());
        tx.rows.delete(writer.with_item(child))
    }

    /// Sweep authored links only for final departures. Keep reclaimable
    /// rows and their linked neighbors together until the pool settles.
    pub(in crate::commit) fn sweep(
        &mut self,
        tx: &mut Tx,
        boundary: &Boundary,
    ) -> Result<(), Error> {
        if self.unclaimed.is_empty() {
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
        if gone.is_empty() {
            return Ok(());
        }
        self.visits += worth_id::usize_to_u64(gone.len());
        for key in &boundary.running {
            if let Some(pool) = self.pools.get(key) {
                for child in pool.departing.values().flat_map(BTreeMap::values) {
                    self.unclaimed.extend(gone.remove_entry(child));
                }
            }
        }
        let anonymous = |tx: &Tx, kind| {
            let decl = tx.schema.relation(kind).ok();
            decl.is_none_or(|d| d.identified().is_none())
        };
        // Start at the closing side of a link to an unfinished pool.
        // Only its connected component needs to follow the held row.
        let mut pending = Vec::new();
        if !self.unclaimed.is_empty() {
            for &row in gone.keys() {
                if incident(&mut tx.rows, row)?.into_iter().any(|edge| {
                    let other = if edge.from == row { edge.to } else { edge.from };
                    anonymous(tx, edge.kind) && self.unclaimed.contains_key(&other)
                }) {
                    pending.push(row);
                }
            }
            for row in &pending {
                self.unclaimed.extend(gone.remove_entry(row));
            }
        }
        while let Some(row) = pending.pop() {
            for edge in incident(&mut tx.rows, row)? {
                let other = if edge.from == row { edge.to } else { edge.from };
                if anonymous(tx, edge.kind)
                    && let Some(stood) = gone.remove(&other)
                {
                    self.unclaimed.insert(other, stood);
                    pending.push(other);
                }
            }
        }
        for &row in gone.keys() {
            links::follow(tx, row)?;
        }
        for &row in gone.keys() {
            for edge in incident(&mut tx.rows, row)? {
                if anonymous(tx, edge.kind)
                    && gone.contains_key(&edge.from)
                    && gone.contains_key(&edge.to)
                {
                    tx.drop_edge(edge)?;
                }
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
