//! Splits and merges that kept a sibling's holder. The row moves in its own
//! wave, so readers never see it leave. Its lineage rests on no declared
//! parent leaving the pool, which a later writer can still disprove.
use super::boundary::{Boundary, PoolKey};
use super::names::{held, Pool};
use super::write::{Context, Renewals};
use super::{erase_unclaimed, previous, Emissions, Error, Local, Owned, Pending, Tx};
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
    /// The transferred slots naming each parent. Entries can be stale.
    parents: BTreeMap<(PoolKey, Local), BTreeSet<(EntityId, Local)>>,
    /// The writers whose pool has not closed since, and their partitions.
    open: BTreeMap<PoolKey, BTreeMap<EntityId, u64>>,
}

type Returning = BTreeMap<Local, (EntityId, EntityId)>;

enum Pass<'a> {
    Reclaim(&'a mut Returning),
    Running(&'a mut BTreeSet<(PoolKey, EntityId)>),
    Closing,
}

impl Transfer {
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
            writers.insert((subject, local.clone()));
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

    /// Ignore stale edges after withdrawal or a new request at the same slot.
    fn children<'a>(
        &'a self,
        key: PoolKey,
        parent: &'a Local,
    ) -> impl Iterator<Item = (EntityId, &'a Local, EntityId, Vec<Local>)> + 'a {
        self.parents
            .get(&(key, parent.clone()))
            .into_iter()
            .flatten()
            .filter_map(move |(subject, local)| {
                let transfer = self.writers.get(&(key, *subject))?;
                let &(child, _) = transfer.holders.get(local)?;
                let parents = transfer.rows.names.get(local)?.parents(local.0);
                parents
                    .contains(parent)
                    .then_some((*subject, local, child, parents))
            })
    }

    /// Compute the least closed set before writing. Each replacement returns
    /// its old holder to departing, so its local key is itself a parent to
    /// visit. A slot enters the frontier at most once, even on a merge cycle.
    /// Before early binding, also withhold every renewable co-parent the
    /// replacement will consume. Losing that co-parent can force more work.
    fn cascade(
        &self,
        key: PoolKey,
        mut frontier: Vec<Local>,
        mut pass: Pass<'_>,
    ) -> Result<BTreeMap<EntityId, Owned>, Error> {
        let open = self.open.get(&key);
        let mut replaced = BTreeMap::<EntityId, Owned>::new();
        let running = matches!(pass, Pass::Running(_));
        let reclaiming = matches!(pass, Pass::Reclaim(_));
        while let Some(parent) = frontier.pop() {
            for (subject, local, child, parents) in self.children(key, &parent) {
                let settled = !open.is_some_and(|open| open.contains_key(&subject));
                let unseen = !replaced
                    .get(&subject)
                    .is_some_and(|gone| gone.contains_key(local));
                let step = transfer_step(
                    running,
                    settled,
                    unseen,
                    reclaiming,
                    local.clone(),
                    &mut frontier,
                );
                match step {
                    TransferStep::Keep => continue,
                    TransferStep::Wait => {
                        if let Pass::Running(waiting) = &mut pass {
                            waiting.insert((key, subject));
                        }
                        continue;
                    }
                    TransferStep::Reserve => {
                        if let Pass::Reclaim(returning) = &mut pass {
                            let newly_gone = parents
                                .into_iter()
                                .filter(|p| returning.remove(p).is_some());
                            frontier.extend(newly_gone);
                        }
                    }
                    TransferStep::Replace => {}
                    TransferStep::Refuse => {
                        let transfer = self
                            .writers
                            .get(&(key, subject))
                            .ok_or(Error::Corrupt("missing transfer"))?;
                        return Err(transfer.refusal());
                    }
                }
                replaced
                    .entry(subject)
                    .or_default()
                    .insert(local.clone(), child);
            }
        }
        Ok(replaced)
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

    /// Renewable births bind after the pool's lineage has settled. One that
    /// no plan stops from taking back its departed row has kept its parent
    /// key, so it binds before anything judges the transfers under that key.
    pub(super) fn reclaim_renewals(
        &mut self,
        tx: &mut Tx,
        boundary: &Boundary,
    ) -> Result<(), Error> {
        let closing = |&key: &PoolKey| boundary.includes(key.0) && !boundary.runs(key);
        let open = self.transfers.open.keys().copied();
        for key in open.filter(closing).collect::<Vec<_>>() {
            let mut subjects = BTreeMap::<_, BTreeSet<Local>>::new();
            let mut returned = BTreeSet::new();
            for (local, (child, subject)) in self.returning_renewals(tx, key)? {
                subjects.entry(subject).or_default().insert(local);
                returned.insert(child);
            }
            for (subject, back) in subjects {
                self.bind_early(tx, key, subject, &back)?;
            }
            if let Some(pool) = self.pools.get_mut(&key) {
                pool.part(|id| !returned.contains(id));
            }
        }
        Ok(())
    }

    /// The departed rows of `key` that pending renewable births take back
    /// under the same key, and the subjects that list them.
    fn returning_renewals(&self, tx: &mut Tx, key: PoolKey) -> Result<Returning, Error> {
        let mut returning = BTreeMap::new();
        let Some(pool) = self.pools.get(&key) else {
            return Ok(returning);
        };
        // A draft's lineage lands later and can still consume these names.
        if !pool.plans.values().any(|set| set.renewals.is_some())
            || tx.imported.drafted.pools().any(|drafted| drafted == key)
        {
            return Ok(returning);
        }
        let mut consumed = BTreeSet::new();
        let mut lineage = pool.lineage(&self.settled);
        for (&subject, set) in &pool.plans {
            set.reserve_inputs(tx, subject, false, &mut lineage, &mut |needs| {
                consumed.extend(needs.priors);
                Ok(())
            })?;
        }
        for (&subject, set) in &pool.plans {
            let Some(waiting) = &set.renewals else {
                continue;
            };
            let context = waiting.context;
            for (local, plan) in waiting.rows.names.iter() {
                let PlannedName::Birth(birth) = plan else {
                    continue;
                };
                let slot = (key, local.clone());
                if !self.transfers.parents.contains_key(&slot)
                    || !pool.departing.contains_key(local)
                    || tx.imported.slot(context.writer, local).is_some()
                {
                    continue;
                }
                let spec = super::birth::spec(tx, key.1, context.at.scope, birth)?;
                let plan = PlannedName::Birth(spec);
                let row = self.left(tx, (context.writer, key.1), local, Some(&plan), None)?;
                if let Some(row) = row
                    && held(tx, row.id)?.is_some()
                    && consumed.insert(row.id)
                {
                    returning.insert(local.clone(), (row.id, subject));
                }
            }
        }
        // A transfer that lost any parent is written again and consumes the
        // others, so those cannot return either.
        let gone = |(local, rows): (&Local, &BTreeMap<_, _>)| {
            let back = returning.get(local).map(|&(id, _)| id);
            let left = rows.values().any(|&id| Some(id) != back);
            left.then(|| local.clone())
        };
        if !returning.is_empty() {
            let frontier = pool.departing.iter().filter_map(gone).collect();
            self.transfers
                .cascade(key, frontier, Pass::Reclaim(&mut returning))?;
        }
        Ok(returning)
    }

    /// Binds the renewable births at `back` ahead of the rest of their set.
    fn bind_early(
        &mut self,
        tx: &mut Tx,
        key: PoolKey,
        subject: EntityId,
        back: &BTreeSet<Local>,
    ) -> Result<(), Error> {
        let take = |pool: &mut Pool| pool.plans.remove(&subject);
        let mut set = (self.pools.get_mut(&key).and_then(take))
            .ok_or(Error::Corrupt("missing renewal set"))?;
        let waiting = (set.renewals.take()).ok_or(Error::Corrupt("missing renewals"))?;
        let context = waiting.context;
        let (rest, rows) = waiting.rows.split_off(|local| back.contains(local));
        if rest.rows.is_empty() {
            if let Some((_, _, waiting)) = self.cohort.links.get_mut(&context.writer) {
                *waiting = false;
            }
        } else {
            set.renewals = Some(Box::new(Renewals {
                context,
                rows: rest,
            }));
        }
        let held = previous(tx, context.writer)?;
        let (bound, _) = context.write(tx, self, &rows, held, None)?;
        set.plans.extend(bound.plans);
        set.rows.extend(bound.rows);
        let pool = self.pools.entry(key).or_default();
        pool.plans.insert(subject, set);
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
            let pass = if boundary.runs(key) {
                Pass::Running(&mut waiting)
            } else {
                Pass::Closing
            };
            let frontier = pool.departing.keys().cloned().collect();
            for (subject, gone) in self.transfers.cascade(key, frontier, pass)? {
                let transfer = self
                    .transfers
                    .writers
                    .get(&(key, subject))
                    .ok_or(Error::Corrupt("missing transfer"))?;
                replaced.push((key, transfer.clone(), gone));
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
        context.write_fresh(tx, self, &rows, &mut set)?;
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
