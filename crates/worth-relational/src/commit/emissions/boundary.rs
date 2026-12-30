//! Settle ready name plans at each stage boundary. Keep unclaimed
//! departures while their pool may still run. Splits, merges and births
//! that need a later handoff wait without blocking readers.
use super::landing::Landed;
use super::names::{birth_name, complete_split, held, Pool};
use super::{Error, Pending, Settled, Tx};
use crate::constraints::preview_sees;
use crate::derived::wave::{order_of, Visible};
use crate::derived::{signal, DerivedState};
use crate::kernel::{first_pending, handoff_waits, pool_waits};
use crate::naming::is_lineage_row;
use crate::regions::RowRegions;
use crate::rows::{ownership, targets, RowKey, RowSpace};
use crate::schema::{Order, PlannedName, Schema};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};
use worth_signal::SettledRead;
use worth_value::PersistentNameId;

/// A writer's output and the disclosure owner its subject's rows share.
pub(super) type PoolKey = (SchemaAspectId, EntityId);

/// Held writers and pools whose membership can still change.
#[derive(Default)]
pub(in crate::commit) struct Boundary {
    waiting: BTreeSet<RowKey>,
    running: BTreeSet<PoolKey>,
    /// Settling names may itself wake a writer.
    provisional: bool,
}

impl Boundary {
    pub(super) fn runs(&self, key: PoolKey) -> bool {
        self.running.contains(&key)
    }

    pub(super) fn keeps(&self, key: PoolKey) -> bool {
        pool_waits(self.provisional, self.runs(key))
    }

    /// Keep departures and ranked claims until the first round of wakes.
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

fn may_change_set(schema: &Schema, read: SettledRead<RowKey, RowRegions>) -> bool {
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
    /// Unsettled writers hold stages. A current writer that could wake
    /// keeps its pool open, without putting its rank back on hold.
    pub(in crate::commit) fn boundary(
        &self,
        tx: &mut Tx,
        schema: &Schema,
        state: &DerivedState,
        (rows, sees): (&RowSpace, Option<&Visible<'_>>),
        work: &worth_exec::Work,
    ) -> Result<Boundary, Error> {
        let mut boundary = Boundary::default();
        let mut earliest = BTreeMap::new();
        for entry in state.settling(schema, rows, sees) {
            let (node, subject, decl) = entry?;
            if let Order::Ranked { stage, .. } = decl.order {
                let order = (state.item(schema, rows, node)?.0, stage);
                let first = earliest.entry(state.partition(node)?).or_insert(order);
                *first = first_pending(*first, order);
            }
            if decl.emits.is_empty() {
                continue;
            }
            let key = (decl.output(), owner_of(tx, subject)?);
            boundary.running.insert(key);
            if let Some(rank) = self.pools.get(&key).and_then(|p| p.ranks.get(&subject))
                && state.holds(order_of(decl, *rank))
            {
                boundary.waiting.insert(ownership(subject, key.0));
            }
        }
        if earliest.is_empty() {
            return Ok(boundary);
        }
        // Either side of a handoff can change. Include holders even if
        // this wave made no departure, or already settled the name pool.
        // A claim takes precedence over a departure by the same writer.
        let mut writers = BTreeMap::new();
        for (&key, pool) in &self.pools {
            if !boundary.runs(key) && schema.ranked_stage(key.0).is_some() {
                let subjects = pool.departing.values().flat_map(BTreeMap::keys);
                writers.extend(subjects.map(|&subject| ((key, subject), false)));
            }
        }
        // A loan already released its old claim. The lender can still
        // wake on an earlier rank and omit the slot in its replacement.
        for (writer, _) in &self.lent {
            let pool = (writer.aspect(), owner_of(tx, writer.entity())?);
            writers.insert((pool, writer.entity()), true);
        }
        self.cohort
            .ranked_contenders(tx, work, &boundary, &earliest, &mut writers)?;
        for ((key, subject), claim) in writers {
            if boundary.runs(key) {
                continue;
            }
            let Some(at) = rows.placement(subject)? else {
                continue;
            };
            let Some(&first) = earliest.get(&at.cluster) else {
                continue;
            };
            let Some((number, decl)) = schema.producer(key.0) else {
                continue;
            };
            let Order::Ranked { stage, .. } = decl.order else {
                continue;
            };
            let holder = (crate::indexes::rank_of(schema, rows, subject)?, stage);
            let mutable_departure = if claim {
                false
            } else if let Some(node) = state.node_of(crate::derived::Target::root(number, subject))
            {
                let mut reads = state.graph.recorded_reads(node).map_err(signal)?.peekable();
                reads.peek().is_none() || reads.any(|read| may_change_set(schema, read))
            } else {
                true
            };
            if handoff_waits(first, holder, claim, mutable_departure) {
                boundary.running.insert(key);
            }
        }
        Ok(boundary)
    }

    /// Does this boundary settle a writer's plans or a final departure?
    pub(in crate::commit) fn settles(&self, boundary: &Boundary) -> bool {
        self.cohort.waiting().next().is_some()
            || (self.pools.iter()).any(|(&key, pool)| {
                let mut writers = pool.ranks.keys();
                writers.any(|&subject| !boundary.waiting.contains(&ownership(subject, key.0)))
                    || !boundary.runs(key) && !pool.departing.is_empty()
            })
    }

    /// Settles every name `boundary` no longer holds back.
    pub(in crate::commit) fn settle(
        &mut self,
        tx: &mut Tx,
        boundary: &Boundary,
    ) -> Result<(), Error> {
        for (writer, local) in &self.lent {
            let key = (writer.aspect(), owner_of(tx, writer.entity())?);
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
        let mut pools = std::mem::take(&mut self.pools);
        let plans = pools.values().flat_map(|pool| pool.plans.values());
        let live: BTreeSet<_> = plans.flat_map(|set| set.rows.values().copied()).collect();
        // A draft can consume names even with no new rows.
        let mut drafted = BTreeSet::new();
        for key in tx.imported.drafted.pools() {
            if preview_sees(tx.previewer.as_ref(), key.1)? {
                pools.entry(key).or_default();
                drafted.insert(key);
            }
        }
        for (key, mut pool) in pools {
            pool.part(|id| !live.contains(id));
            let running = boundary.runs(key);
            let keep = boundary.keeps(key);
            let mut later = pool.defer(key.0, boundary);
            if running && drafted.contains(&key) {
                later.plans.append(&mut pool.plans);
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
                    if keep {
                        pool.defer_incomplete(tx, &mut later, &self.settled, running, &landed)?;
                    }
                    pool.apply(tx, (key.0, keep), &landed, &self.settled)?;
                }
                later.departing = pool.finish(tx, keep)?;
            }
            if !later.is_empty() {
                self.pools.insert(key, later);
            }
        }
        let pending: BTreeSet<_> = self.pools.values().flat_map(Pool::rows).collect();
        self.fresh.retain(|id| pending.contains(id));
        self.settled.retain(|id, _| pending.contains(id));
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
        self.plans.is_empty() && self.departing.is_empty() && self.ranks.is_empty()
    }

    /// Every row the pool holds or saw depart.
    fn rows(&self) -> impl Iterator<Item = EntityId> + '_ {
        let planned = self.plans.values().flat_map(|set| set.rows.values());
        let departing = self.departing.values().flat_map(BTreeMap::values);
        planned.chain(departing).copied()
    }
}
