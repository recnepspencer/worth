//! Splits and merges that kept a sibling's holder. The row moves in its own
//! wave, so readers never see it leave. Its lineage rests on no declared
//! parent leaving the pool, which a later writer can still disprove.
use super::boundary::{Boundary, PoolKey};
use super::names::{Departing, Pool};
use super::write::Context;
use super::{erase_unclaimed, Emissions, Error, Local, Owned, Pending, Tx};
use crate::kernel::{transfer_step, TransferStep};
use crate::rows::{RowKey, NO_ITEM};
use crate::schema::PlannedName;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};

/// One writer's transferred rows, kept for the rest of the settlement.
#[derive(Clone)]
pub(super) struct Transfer {
    context: Context,
    /// The complete set, to write the rows again on fresh holders.
    rows: Emissions,
    /// Each holder, and the subject whose slot it came from.
    holders: BTreeMap<Local, (EntityId, EntityId)>,
}

/// A long chain can transfer a row at every rank, so a rank cut looks up
/// only the parents that left and the writers whose pool is still open.
#[derive(Clone, Default)]
pub(super) struct Transfers {
    writers: BTreeMap<(PoolKey, EntityId), Transfer>,
    /// The writers whose set names each parent. Entries can be stale.
    parents: BTreeMap<(PoolKey, Local), BTreeSet<EntityId>>,
    /// The writers whose pool has not closed since, and their partitions.
    open: BTreeMap<PoolKey, BTreeMap<EntityId, u64>>,
}

impl Transfer {
    /// The rows with a declared parent among `departing`.
    fn superseded<'a>(
        &'a self,
        departing: &'a Departing,
    ) -> impl Iterator<Item = (&'a Local, EntityId)> {
        self.holders
            .iter()
            .filter(|(local, _)| {
                self.rows.names.get(local).is_some_and(|plan| {
                    let parents = plan.parents(local.0);
                    parents.iter().any(|key| departing.contains_key(key))
                })
            })
            .map(|(local, &(child, _))| (local, child))
    }

    fn refusal(&self) -> Error {
        let split = |local| matches!(self.rows.names.get(local), Some(PlannedName::Split(..)));
        Error::Naming(if self.holders.keys().any(split) {
            "split needs fresh holders"
        } else {
            "merge needs a fresh holder"
        })
    }
}

impl Transfers {
    pub(super) fn record(
        &mut self,
        key: PoolKey,
        (context, rows): (Context, &Emissions),
        local: &Local,
        (child, from): (EntityId, EntityId),
    ) {
        let subject = context.writer.entity();
        for parent in (rows.names.get(local).into_iter()).flat_map(|p| p.parents(local.0)) {
            let writers = self.parents.entry((key, parent)).or_default();
            writers.insert(subject);
        }
        let open = self.open.entry(key).or_default();
        open.insert(subject, context.at.cluster);
        (self.writers.entry((key, subject)))
            .or_insert_with(|| Transfer {
                context,
                rows: rows.clone(),
                holders: BTreeMap::new(),
            })
            .holders
            .insert(local.clone(), (child, from));
    }

    /// Forgets the transfer of `child`; answers the subject it came from.
    pub(super) fn release(
        &mut self,
        key: PoolKey,
        subject: EntityId,
        (local, child): (&Local, EntityId),
    ) -> Option<EntityId> {
        let transfer = self.writers.get_mut(&(key, subject))?;
        let &(_, from) = transfer.holders.get(local).filter(|h| h.0 == child)?;
        transfer.holders.remove(local);
        if transfer.holders.is_empty() {
            self.writers.remove(&(key, subject));
            if let Some(open) = self.open.get_mut(&key) {
                open.remove(&subject);
            }
        }
        Some(from)
    }

    /// The pools of `output` with a transfer a later writer can disprove,
    /// and the partitions that writer would run in.
    pub(super) fn open(
        &self,
        output: SchemaAspectId,
    ) -> impl Iterator<Item = (PoolKey, impl Iterator<Item = u64> + '_)> + '_ {
        self.open
            .range((output, NO_ITEM)..)
            .take_while(move |(key, _)| key.0 == output)
            .map(|(&key, writers)| (key, writers.values().copied()))
    }

    /// Only a final close retires names, and a reader they wake is later
    /// than the pool. No round is left to write these rows again.
    pub(super) fn close(&mut self, boundary: &Boundary) {
        self.open.retain(|&key, _| boundary.keeps(key));
    }

    /// Judges the rows of `key` whose declared parents have left by now.
    fn judge(
        &self,
        key: PoolKey,
        departing: &Departing,
        running: bool,
    ) -> Vec<(EntityId, TransferStep)> {
        let open = self.open.get(&key);
        let affected: BTreeSet<_> = departing
            .keys()
            .filter_map(|local| self.parents.get(&(key, local.clone())))
            .flatten()
            .copied()
            .collect();
        let steps = affected.into_iter().filter_map(|subject| {
            let transfer = self.writers.get(&(key, subject))?;
            let gone = transfer.superseded(departing).next().is_some();
            let settled = !open.is_some_and(|open| open.contains_key(&subject));
            Some((subject, transfer_step(running, settled, gone)))
        });
        steps.collect()
    }
}

impl Pending {
    /// A new set of `writer` chooses its transferred holders again.
    pub(super) fn withdraw_transfers(
        &mut self,
        tx: &mut Tx,
        (writer, owner): (RowKey, EntityId),
        held: &mut Owned,
    ) -> Result<(), Error> {
        let key = ((writer.aspect(), owner), writer.entity());
        let Some(transfer) = self.transfers.writers.get(&key) else {
            return Ok(());
        };
        for (local, (child, _)) in transfer.holders.clone() {
            held.remove(&local);
            self.depart(tx, writer, local, child)?;
        }
        Ok(())
    }

    /// Judges every transfer in the closing pools by the parents that have
    /// left by now. Answers the subjects that must wait for the pool.
    pub(super) fn judge_transfers(
        &mut self,
        tx: &mut Tx,
        boundary: &Boundary,
    ) -> Result<BTreeSet<(PoolKey, EntityId)>, Error> {
        let mut waiting = BTreeSet::new();
        let mut replaced = Vec::new();
        for (&key, pool) in &self.pools {
            if !boundary.includes(key.0) {
                continue;
            }
            let steps = (self.transfers).judge(key, &pool.departing, boundary.runs(key));
            for (subject, step) in steps {
                let Some(transfer) = self.transfers.writers.get(&(key, subject)) else {
                    continue;
                };
                match step {
                    TransferStep::Keep => {}
                    TransferStep::Wait => {
                        waiting.insert((key, subject));
                    }
                    TransferStep::Replace => {
                        let gone = transfer.superseded(&pool.departing);
                        let gone = gone.map(|(local, child)| (local.clone(), child)).collect();
                        replaced.push((key, transfer.clone(), gone));
                    }
                    TransferStep::Refuse => return Err(transfer.refusal()),
                }
            }
        }
        if replaced.is_empty() {
            return Ok(waiting);
        }
        for (key, transfer, gone) in replaced {
            self.replace(tx, key, &transfer, gone)?;
        }
        erase_unclaimed(tx, self)?;
        Ok(waiting)
    }

    /// Writes the superseded rows on fresh holders. The old ones return to
    /// the pool with their names, to retire when it closes.
    fn replace(
        &mut self,
        tx: &mut Tx,
        key: PoolKey,
        transfer: &Transfer,
        gone: Owned,
    ) -> Result<(), Error> {
        let context = transfer.context;
        let (writer, subject) = (context.writer, context.writer.entity());
        let take = |pool: &mut Pool| pool.plans.remove(&subject);
        let mut set = (self.pools.get_mut(&key).and_then(take)).unwrap_or_default();
        let (_, rows) = transfer.rows.split_off(|local| gone.contains_key(local));
        for (local, child) in gone {
            set.rows.remove(&local);
            set.plans.remove(&local);
            self.depart(tx, writer, local, child)?;
        }
        let (bound, _) = context.write(tx, self, &rows, None)?;
        set.rows.extend(bound.rows);
        set.plans.extend(bound.plans);
        let (_, decl) =
            (tx.schema.producer(writer.aspect())).ok_or(Error::Corrupt("missing emitter"))?;
        if !decl.links.is_empty() {
            (self.cohort.links.entry(writer))
                .or_insert_with(|| (key.1, transfer.rows.clone(), false));
        }
        self.plan((writer, context.rank.map_or(0, |r| r.rank)), key.1, set);
        Ok(())
    }
}
