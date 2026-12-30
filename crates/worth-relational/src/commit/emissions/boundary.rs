//! Settle ready name plans at each stage boundary. Keep unclaimed
//! departures while their pool may still run. Splits, merges and births
//! that need a later handoff wait without blocking readers.
use super::landing::Landed;
use super::names::{birth_name, complete_split, held, Pool};
use super::{Error, Pending, Settled, Tx};
use crate::constraints::preview_sees;
use crate::derived::{signal, DerivedState};
use crate::naming::is_lineage_row;
use crate::regions::RowRegions;
use crate::rows::{ownership, targets, RowKey, RowSpace};
use crate::schema::{GroupSet, PlannedName, Schema};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};
use worth_signal::SettledRead;
use worth_value::PersistentNameId;

/// A writer's output and the disclosure owner its subject's rows share.
pub(super) type PoolKey = (SchemaAspectId, EntityId);

mod writers;
pub(in crate::commit) use writers::Writers;

/// Held writers and pools that may still reclaim departures.
#[derive(Default)]
pub(in crate::commit) struct Boundary {
    outputs: Option<BTreeSet<SchemaAspectId>>,
    waiting: BTreeSet<RowKey>,
    pub(super) running: BTreeSet<PoolKey>,
    /// Settling names may itself wake a writer.
    provisional: bool,
}

impl Boundary {
    pub(super) fn includes(&self, output: SchemaAspectId) -> bool {
        self.outputs
            .as_ref()
            .is_none_or(|set| set.contains(&output))
    }

    pub(super) fn runs(&self, key: PoolKey) -> bool {
        !self.includes(key.0) || self.running.contains(&key)
    }

    pub(super) fn keeps(&self, key: PoolKey) -> bool {
        crate::kernel::pool_waits(self.provisional, self.runs(key))
    }

    /// Keep all departures until the first round of wakes.
    pub(in crate::commit) fn provisional(mut self) -> Self {
        self.provisional = true;
        self
    }
}

/// The disclosure owner whose pool the rows `subject` emits settle in.
pub(super) fn owner_of(tx: &mut Tx, subject: EntityId) -> Result<EntityId, Error> {
    let Some(via) = (tx.schema.classes().child(subject.table())).map(|class| class.via) else {
        return Ok(subject);
    };
    let owners = targets(&mut tx.rows, subject, via)?;
    Ok(owners.first().copied().unwrap_or(subject))
}

fn may_gain_writer(schema: &Schema, read: SettledRead<RowKey, RowRegions>) -> bool {
    match read {
        SettledRead::Row { key, seen, .. } => {
            seen.is_none()
                || is_lineage_row(&key)
                || schema.emitted_row(&key)
                || schema.produces(key.aspect())
        }
        SettledRead::Range { .. } | SettledRead::Node { .. } | SettledRead::Region { .. } => true,
    }
}

impl Pending {
    /// An external reader needs every writer. An internal ranked reader
    /// can also need the completed part of its own partition.
    pub(in crate::commit) fn boundary(
        &self,
        (tx, work): (&mut Tx, &worth_exec::Work),
        state: &DerivedState,
        rows: &RowSpace,
        (busy, writers): (&GroupSet, &Writers),
        visits: &mut u64,
    ) -> Result<Option<Boundary>, Error> {
        let schema = &tx.schema.clone();
        if self.outputs.is_empty() {
            return Ok(None);
        }
        let mut all = busy.clone();
        for output in self.unfinished() {
            if let Some((_, d)) = schema.producer(output) {
                all.insert(d.group);
            }
        }
        let mut outputs = BTreeSet::new();
        let mut boundary = Boundary::default();
        let mut contenders = BTreeMap::new();
        for output in self.unfinished() {
            *visits += 1;
            let Some((_, d)) = schema.producer(output) else {
                continue;
            };
            if !schema.opens(d.group, &all) {
                continue;
            }
            if busy.contains(d.group) && !schema.needs_rank_cuts(d.group) {
                continue;
            }
            outputs.insert(output);
            if !busy.contains(d.group) {
                continue;
            }
            for (&key, pool) in self.for_output(output) {
                *visits += 1;
                if writers.pools.contains_key(&key) {
                    boundary.running.insert(key);
                    for &subject in pool.ranks.keys() {
                        *visits += 1;
                        let w = ownership(subject, output);
                        if writers.subjects.contains(&w) {
                            boundary.waiting.insert(w);
                        }
                    }
                    continue;
                }
                let departing = pool.departing.values().flat_map(BTreeMap::keys);
                // An earlier rank can still wake a writer after a miss, even
                // one that withdrew only provisional rows.
                let withdrawn = departing.chain(pool.tentative.iter().map(|(_, subject)| subject));
                contenders.extend(withdrawn.map(|&subject| ((key, subject), false)));
            }
        }
        // Targets never order callbacks. A frozen set can close alongside
        // its targets, or after them. Propagate holds back to requesters
        // without delaying any unrelated group that can supply a value.
        let mut blocked = Vec::new();
        let mut requesters = BTreeMap::<_, Vec<_>>::new();
        for &output in &outputs {
            let Some((_, d)) = schema.producer(output) else {
                continue;
            };
            for &table in &d.targets {
                let Some(target) = schema.emitter(table) else {
                    continue;
                };
                let Some((_, writer)) = schema.producer(target) else {
                    continue;
                };
                if busy.contains(writer.group)
                    || !schema.opens(writer.group, &all)
                    || self.outputs.contains(&target) && !outputs.contains(&target)
                {
                    blocked.push(output);
                } else {
                    requesters.entry(target).or_default().push(output);
                }
            }
        }
        while let Some(output) = blocked.pop() {
            if outputs.remove(&output) {
                blocked.extend(requesters.remove(&output).unwrap_or_default());
            }
        }
        if outputs.is_empty() {
            return Ok(None);
        }
        boundary.outputs = Some(outputs);
        // A pending arrival may still wake the opening holder, even
        // without a departure in this wave. Include both sides of the transfer.
        self.cohort
            .ranked_contenders(tx, work, &boundary, writers, &mut contenders)?;
        for ((key, subject), claim) in contenders {
            *visits += 1;
            // The provisional pass can finish the name pool while a
            // ranked claim is still pending. A newly woken writer in the
            // same pool holds the claim even at the holder's exact rank.
            if writers.pools.contains_key(&key) {
                boundary.running.insert(key);
                continue;
            }
            if boundary.runs(key) {
                continue;
            }
            let Some((number, decl)) = schema.producer(key.0) else {
                continue;
            };
            let Some(at) = rows.placement(subject)? else {
                continue;
            };
            let Some(first) = writers.first(decl.group, at.cluster) else {
                continue;
            };
            let holder = (crate::indexes::rank_of(schema, rows, subject)?, decl.level);
            let mutable = if claim {
                false
            } else if let Some(node) = state.node_of(crate::derived::Target::root(number, subject))
            {
                let mut reads = state.graph.recorded_reads(node).map_err(signal)?.peekable();
                reads.peek().is_none() || reads.any(|read| may_gain_writer(schema, read))
            } else {
                true
            };
            if crate::kernel::handoff_waits(first, holder, claim, mutable) {
                boundary.running.insert(key);
            }
        }
        Ok(Some(boundary))
    }

    fn for_output(&self, output: SchemaAspectId) -> impl Iterator<Item = (&PoolKey, &Pool)> {
        self.pools
            .range((output, crate::rows::NO_ITEM)..)
            .take_while(move |(key, _)| key.0 == output)
    }

    /// Does this boundary settle a writer's plans or a final departure?
    pub(in crate::commit) fn settles(&mut self, boundary: &Boundary) -> bool {
        let mut visits = 0;
        let found = self.cohort.waiting().any(|w| boundary.includes(w.aspect()))
            || self
                .unfinished()
                .filter(|&id| boundary.includes(id))
                .any(|id| {
                    self.for_output(id).any(|(&key, pool)| {
                        visits += 1;
                        pool.ranks.keys().any(|&subject| {
                            visits += 1;
                            !boundary.waiting.contains(&ownership(subject, key.0))
                        }) || !boundary.runs(key)
                            && !(pool.departing.is_empty() && pool.tentative.is_empty())
                    })
                });
        self.visits += visits;
        found
    }

    /// Settles every name `boundary` no longer holds back.
    pub(in crate::commit) fn settle(
        &mut self,
        tx: &mut Tx,
        boundary: &Boundary,
    ) -> Result<(), Error> {
        for ((writer, local), loan) in &self.lent {
            if !boundary.includes(writer.aspect()) {
                continue;
            }
            let key = (writer.aspect(), owner_of(tx, writer.entity())?);
            // A tentative lender still has a claim. Its whole plan waits
            // for the competing writers, then apply decides exclusivity.
            if loan.is_some() {
                continue;
            }
            if !boundary.keeps(key) {
                return Err(Error::Schema("emitted identity already exists"));
            }
            // A lender cannot assign the borrowed name to a replacement.
            if let Some(pool) = self.pools.get_mut(&key)
                && let Some(set) = pool.plans.get_mut(&writer.entity())
            {
                set.plans.remove(local);
            }
        }
        let mut pools = BTreeMap::new();
        if let Some(outputs) = &boundary.outputs {
            for &output in outputs {
                let keys: Vec<_> = self.for_output(output).map(|(&k, _)| k).collect();
                for key in keys {
                    pools.extend(self.pools.remove_entry(&key));
                }
            }
        } else {
            pools = std::mem::take(&mut self.pools);
        }
        let mut processed = BTreeSet::new();
        for pool in pools.values() {
            self.visits += worth_id::usize_to_u64(pool.ranks.len() + pool.plans.len());
            processed.extend(pool.rows());
        }
        let plans = pools.values().flat_map(|pool| pool.plans.values());
        let live: BTreeSet<_> = plans.flat_map(|set| set.rows.values().copied()).collect();
        // A draft can consume names even with no new rows.
        let mut drafted = BTreeSet::new();
        for key in tx.imported.drafted.pools() {
            if boundary.includes(key.0) && preview_sees(tx.previewer.as_ref(), key.1)? {
                pools.entry(key).or_default();
                drafted.insert(key);
            }
        }
        for (key, mut pool) in pools {
            pool.part(|id| !live.contains(id));
            pool.tentative.retain(|(id, _)| !live.contains(id));
            let running = boundary.runs(key);
            let keep = boundary.keeps(key);
            let mut later = pool.defer(key.0, boundary);
            if keep {
                later.tentative = std::mem::take(&mut pool.tentative);
            }
            if running && drafted.contains(&key) {
                later.plans.append(&mut pool.plans);
                later.reservations = pool.reservations;
                later.departing = pool.departing;
            } else {
                // Newly born names must also wait for unconsumed departures.
                let landed = pool.carry(tx, key, &self.settled)?;
                if keep {
                    pool.defer_incomplete(tx, &mut later, &self.settled, running, &landed)?;
                }
                pool.apply(tx, (key.0, keep), &landed, &self.settled)?;
                // Live successors consume their parents in apply. Only now
                // can a renewable root choose its occurrence and holder.
                if pool.plans.values().any(|set| set.renewals.is_some()) {
                    pool.bind_renewals(tx, self)?;
                    processed.extend(pool.rows());
                    if keep {
                        pool.defer_incomplete(tx, &mut later, &self.settled, running, &landed)?;
                    }
                    pool.apply(tx, (key.0, keep), &landed, &self.settled)?;
                }
                later.reservations = std::mem::take(&mut pool.reservations);
                later.departing = pool.finish(tx, keep)?;
            }
            if !later.is_empty() {
                for id in later.rows() {
                    processed.remove(&id);
                }
                self.pools.insert(key, later);
            }
        }
        self.visits += worth_id::usize_to_u64(processed.len());
        for id in processed {
            self.settled.remove(&id);
        }
        if !boundary.provisional {
            // Authored links awaiting another pool do not supply values.
            // Waiting for that pool here can block its own prerequisites.
            let closed: Vec<_> = self
                .unfinished()
                .filter(|&output| {
                    boundary.includes(output)
                        && self.for_output(output).next().is_none()
                        && !self.cohort.pending(output)
                        && !self.awaits_sweep(&tx.schema, output)
                })
                .collect();
            for output in closed {
                self.outputs.remove(&output);
            }
        }
        Ok(())
    }
}

/// Whether a planned name's lineage may yet change, and the departing rows
/// whose names it takes.
type Lineage = (bool, Vec<EntityId>);

impl Pool {
    /// Move held writers' ranks and plans, leaving their departures.
    fn defer(&mut self, output: SchemaAspectId, boundary: &Boundary) -> Pool {
        let mut later = Pool::default();
        for (subject, rank) in self.ranks.extract_if(.., |&id, _| {
            boundary.waiting.contains(&ownership(id, output))
        }) {
            later.ranks.insert(subject, rank);
            later.plans.extend(self.plans.remove_entry(&subject));
        }
        later
    }

    /// Defer incomplete lineages and all plans sharing their priors.
    /// Leave their ranks behind so readers can run.
    fn defer_incomplete(
        &mut self,
        tx: &mut Tx,
        later: &mut Pool,
        settled: &Settled,
        running: bool,
        landed: &Landed,
    ) -> Result<(), Error> {
        if self.plans.is_empty() {
            return Ok(());
        }
        let mut kept = BTreeSet::new();
        for &id in self.departing.values().flat_map(BTreeMap::values) {
            kept.extend(held(tx, id)?);
        }
        // A subject's plans settle together. Follow shared priors once,
        // without rereading the naming index on each transitive step.
        let mut splits = BTreeMap::<_, Vec<_>>::new();
        let mut users = BTreeMap::<_, Vec<_>>::new();
        let mut inputs = BTreeMap::<_, Vec<_>>::new();
        let mut waiting: Vec<_> = later.plans.keys().copied().collect();
        for (&subject, set) in self.plans.iter().chain(&later.plans) {
            let (rows, plans) = (&set.rows, &set.plans);
            for (local, plan) in plans {
                let Some(&id) = rows.get(local) else { continue };
                if self.reservations.contains(id) {
                    if running || self.reservations.contested(id)? {
                        waiting.push(subject);
                    }
                    continue;
                }
                if landed.rows.contains(&id) || landed.merges.contains_key(&id) {
                    continue;
                }
                let (wait, priors) =
                    self.lineage(tx, (subject, local, id), plan, (settled, &kept))?;
                if wait {
                    waiting.push(subject);
                }
                for prior in priors {
                    if let PlannedName::Split(_, side) = plan {
                        splits.entry(prior).or_default().push(side);
                    }
                    users.entry(prior).or_default().push(subject);
                    inputs.entry(subject).or_default().push(prior);
                }
            }
        }
        // A running sibling can add a side even to a valid split.
        // Otherwise settle it now so its readers wake before the sweep.
        for (prior, sides) in splits {
            if running || !complete_split(sides.into_iter()) {
                waiting.extend(users.remove(&prior).into_iter().flatten());
            }
        }
        while let Some(subject) = waiting.pop() {
            later.plans.extend(self.plans.remove_entry(&subject));
            self.ranks.remove(&subject);
            for prior in inputs.remove(&subject).into_iter().flatten() {
                waiting.extend(users.remove(&prior).into_iter().flatten());
            }
        }
        Ok(())
    }

    /// Resolve the plan against names still held by departing rows.
    fn lineage(
        &self,
        tx: &mut Tx,
        (subject, local, id): (EntityId, &super::Local, EntityId),
        plan: &PlannedName<crate::naming::NameSpec>,
        (settled, kept): (&Settled, &BTreeSet<PersistentNameId>),
    ) -> Result<Lineage, Error> {
        let named = held(tx, id)?.is_some();
        let needs: Vec<_> = match plan {
            PlannedName::Birth(spec) => {
                let wait = !named && !kept.is_empty() && kept.contains(&birth_name(spec));
                return Ok((wait, Vec::new()));
            }
            PlannedName::Retire => return Ok((false, Vec::new())),
            PlannedName::Split(..) | PlannedName::Merge(_) if named => {
                return Ok((false, Vec::new()));
            }
            PlannedName::Split(..) | PlannedName::Merge(_) => plan.parents(local.0),
            PlannedName::MergeKeeping(keeper, absorbed) => {
                let stood = settled.get(&id).map(|stood| &stood.merge);
                if named
                    && (*keeper != local.1 || stood.is_some_and(|s| s.states(keeper, absorbed)))
                {
                    return Ok((false, Vec::new()));
                }
                let keeps = (!named).then(|| (local.0, keeper.clone()));
                (absorbed.iter().map(|key| (local.0, key.clone())))
                    .chain(keeps)
                    .collect()
            }
        };
        let priors: Vec<_> = needs
            .iter()
            .filter_map(|key| self.prior(subject, key).ok())
            .collect();
        Ok((priors.len() < needs.len(), priors))
    }

    fn is_empty(&self) -> bool {
        self.plans.is_empty()
            && self.departing.is_empty()
            && self.tentative.is_empty()
            && self.ranks.is_empty()
    }

    /// Every row the pool holds or saw depart.
    fn rows(&self) -> impl Iterator<Item = EntityId> + '_ {
        let planned = self.plans.values().flat_map(|set| set.rows.values());
        let departing = self.departing.values().flat_map(BTreeMap::values);
        planned.chain(departing).copied()
    }
}
