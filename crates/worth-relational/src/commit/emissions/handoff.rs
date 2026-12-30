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
    pub(in crate::commit) cohort: super::cohort::Cohort,
    pub(super) pools: BTreeMap<(SchemaAspectId, EntityId), Pool>,
    /// Rows not named yet. One that departs again was never a prior.
    pub(super) fresh: BTreeSet<EntityId>,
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
        ..
    } = OwnershipRow::decode(cell)?;
    let local = (at.item().table().get(), key.clone());
    settled.extend(merge.map(|merge| (at.item(), Standing { at, key, merge })));
    Ok(local)
}

impl Pending {
    /// Output, subject and rank of each writer with unsettled names.
    pub(in crate::commit) fn unnamed(
        &self,
    ) -> impl Iterator<Item = (SchemaAspectId, EntityId, u64)> {
        self.cohort
            .waiting()
            .chain(self.pools.iter().flat_map(|(&(output, _), pool)| {
                pool.ranks.iter().map(move |(&id, &r)| (output, id, r))
            }))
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
        let left = departures.and_then(|rows| {
            let prior = rows.get(local)?;
            prior.get(&writer.entity()).or_else(|| {
                if tx.schema.address(worth_id::TableId::new(local.0)).is_some() {
                    prior.values().find(|id| self.unclaimed.contains_key(id))
                } else {
                    None
                }
            })
        });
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
        let pool = self.pools.entry(key).or_default();
        pool.plans.remove(&subject);
        pool.ranks.insert(subject, rank);
        if !self.fresh.remove(&child) {
            (pool.departing.entry(local).or_default()).insert(subject, child);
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
        self.unclaimed.insert(child, Vec::new());
        tx.rows.delete(writer.with_item(child))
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
        let mut gone = std::mem::take(&mut self.unclaimed);
        for (&key, pool) in &self.pools {
            if boundary.runs(key) {
                for child in pool.departing.values().flat_map(BTreeMap::values) {
                    self.unclaimed.extend(gone.remove_entry(child));
                }
            }
        }
        let anonymous = |tx: &Tx, kind| {
            let decl = tx.schema.relation(kind).ok();
            decl.is_none_or(|d| d.identified().is_none())
        };
        // Follow links out from reclaimable rows once, including chains.
        let mut pending: Vec<_> = self.unclaimed.keys().copied().collect();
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
