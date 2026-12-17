//! A stage boundary settles only the names of writers that no longer wait.
//! A writer held behind the boundary may still run and claim its own plans,
//! so they stay pending until a boundary it runs before, or the
//! settlement's end, settles them. Rows that already left a slot settle
//! with whichever writer of the pool settles now: a sibling may split or
//! merge them, and while a writer of the pool may still run, a departing row
//! no lineage consumed keeps its name and stays unclaimed. A split, which
//! one of those writers may give another side, a merge whose prior has yet
//! to depart, or a birth of the name a row that left still keeps, waits for
//! them too, without holding any reader.
use super::landing::Landed;
use super::names::{birth_name, complete_split, held, parents, Pool};
use super::{Error, Pending, Settled, Tx};
use crate::constraints::preview_sees;
use crate::derived::wave::{order_of, Visible};
use crate::derived::DerivedState;
use crate::rows::{ownership, targets, RowKey, RowSpace};
use crate::schema::{PlannedName, Schema};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::PersistentNameId;

/// A writer's output and the disclosure owner its subject's rows share.
type PoolKey = (SchemaAspectId, EntityId);

/// What a boundary leaves pending: the writers, each a subject's ownership
/// range, still held behind it, and the pools whose producers may run.
#[derive(Default)]
pub(in crate::commit) struct Boundary {
    waiting: BTreeSet<RowKey>,
    running: BTreeSet<PoolKey>,
    /// Whether every pool may still run: the names settled may yet wake a
    /// producer that claims or splits a row that left.
    provisional: bool,
}

impl Boundary {
    /// Whether the writer `writer` of a subject waits for a later boundary.
    fn waits(&self, writer: RowKey) -> bool {
        self.waiting.contains(&writer)
    }

    /// Whether some subject of the pool `key` may still run.
    pub(super) fn runs(&self, key: PoolKey) -> bool {
        self.running.contains(&key)
    }

    /// Keep departing rows and loans until readers of newly settled
    /// names have had a chance to wake their writers.
    fn keeps(&self, key: PoolKey) -> bool {
        self.provisional || self.runs(key)
    }

    /// The same boundary before the names it settles wake their readers:
    /// every row that left stays, unclaimed and named.
    pub(in crate::commit) fn provisional(mut self) -> Self {
        self.provisional = true;
        self
    }
}

/// The disclosure owner whose pool the rows `subject` emits settle in.
fn owner_of(tx: &mut Tx, subject: EntityId) -> Result<EntityId, Error> {
    let Some(via) = (tx.schema.classes().child(subject.table())).map(|class| class.via) else {
        return Ok(subject);
    };
    let owners = targets(&mut tx.rows, subject, via)?;
    Ok(owners.first().copied().unwrap_or(subject))
}

impl Pending {
    /// Only visible, unsettled writers can wait. A deleted subject may
    /// still have a rank in the pool, but no writer to run at that rank.
    pub(in crate::commit) fn boundary(
        &self,
        tx: &mut Tx,
        schema: &Schema,
        state: &DerivedState,
        (rows, sees): (&RowSpace, Option<&Visible<'_>>),
    ) -> Result<Boundary, Error> {
        let mut boundary = Boundary::default();
        for entry in state.settling(schema, rows, sees) {
            let (_, subject, decl) = entry?;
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
        Ok(boundary)
    }

    /// Whether `boundary` settles any name: a writer's that no longer
    /// waits, or a departing row's whose producer no longer runs.
    pub(in crate::commit) fn settles(&self, boundary: &Boundary) -> bool {
        (self.pools.iter()).any(|(&key, pool)| {
            let mut writers = pool.ranks.keys();
            writers.any(|&subject| !boundary.waits(ownership(subject, key.0)))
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
            // The lender must omit this slot on a later run. Its current
            // plan cannot give the borrowed name to a replacement row.
            if let Some(pool) = self.pools.get_mut(&key)
                && let Some((_, plans)) = pool.plans.get_mut(&writer.entity())
            {
                plans.remove(local);
            }
        }
        let mut pools = std::mem::take(&mut self.pools);
        let plans = pools.values().flat_map(|pool| pool.plans.values());
        let live: BTreeSet<_> = plans.flat_map(|(rows, _)| rows.values().copied()).collect();
        // A draft can consume names even with no new rows. Its lineage must
        // land as a whole, including when this pool also has local plans.
        let mut drafted = BTreeSet::new();
        for key in tx.imported.drafted.pools() {
            if preview_sees(tx.previewer.as_ref(), key.1)? {
                pools.entry(key).or_default();
                drafted.insert(key);
            }
        }
        for (key, mut pool) in pools {
            pool.part(|id| !live.contains(id));
            let keep = boundary.keeps(key);
            let mut later = pool.defer(key.0, boundary);
            let running = boundary.runs(key);
            if running && drafted.contains(&key) {
                later.plans.append(&mut pool.plans);
                later.departing = pool.departing;
            } else {
                // Land the draft first. Local births still have to wait
                // for departing names the draft did not consume.
                let landed = pool.carry(tx, key, &self.settled)?;
                if keep {
                    pool.defer_incomplete(tx, &mut later, &self.settled, running, &landed)?;
                }
                later.departing = pool.apply(tx, (key.0, keep), &landed, &self.settled)?;
            }
            if !later.is_empty() {
                self.pools.insert(key, later);
            }
        }
        // What still waits is still unnamed, or still stands where it did.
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
    /// Takes out the plans and ranks of the subjects whose writer of
    /// `output` waits at `boundary`. The rows that left them stay.
    fn defer(&mut self, output: SchemaAspectId, boundary: &Boundary) -> Pool {
        let mut later = Pool::default();
        for (subject, rank) in self
            .ranks
            .extract_if(.., |&id, _| boundary.waits(ownership(id, output)))
        {
            later.ranks.insert(subject, rank);
            later.plans.extend(self.plans.remove_entry(&subject));
        }
        later
    }

    /// Moves to `later` the plan of each subject with a lineage a writer
    /// that may still run could yet complete: a split, which another writer
    /// may give a side; a merge whose prior has yet to depart; a birth of a
    /// name a departing row keeps until it retires; or one taking a name a
    /// plan in `later` takes too, which settles with it. Its rank stays
    /// behind, so no reader waits for it.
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
        for (&subject, (rows, plans)) in self.plans.iter().chain(&later.plans) {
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

    /// The lineage `plan` gives the row `id` in the slot `local` of
    /// `subject`, while departing rows keep the names `kept`.
    fn lineage(
        &self,
        tx: &mut Tx,
        (subject, local, id): (EntityId, &super::Local, EntityId),
        plan: &PlannedName,
        (settled, kept): (&Settled, &BTreeSet<PersistentNameId>),
    ) -> Result<Lineage, Error> {
        let named = held(tx, id)?.is_some();
        let needs: Vec<_> = match plan {
            PlannedName::Birth(scheme, occurrence) => {
                let wait =
                    !named && !kept.is_empty() && kept.contains(&birth_name(*scheme, occurrence));
                return Ok((wait, Vec::new()));
            }
            PlannedName::Retire => return Ok((false, Vec::new())),
            PlannedName::Split(..) | PlannedName::Merge(_) if named => {
                return Ok((false, Vec::new()))
            }
            PlannedName::Split(..) | PlannedName::Merge(_) => parents(local.0, plan),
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
        let planned = self.plans.values().flat_map(|(rows, _)| rows.values());
        let departing = self.departing.values().flat_map(BTreeMap::values);
        planned.chain(departing).copied()
    }
}
