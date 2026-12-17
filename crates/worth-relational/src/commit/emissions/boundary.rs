//! A stage boundary settles only the names of writers that no longer wait.
//! A writer held behind the boundary may still run, and claim or split the
//! rows that already left its slots, so its plans, its departing rows and
//! the rows that left it stay pending until a boundary it runs before, or
//! the settlement's end, settles them. A writer that settles may still have
//! siblings to run, each a subject of the same producer, and a sibling may
//! split or merge a row that left this one: while any may still run, a
//! departing row no lineage consumed keeps its name and stays unclaimed.
use super::names::{Departing, Pool};
use super::{Error, Pending, Tx};
use crate::constraints::preview_sees;
use crate::derived::DerivedState;
use crate::rows::{ownership, RowKey};
use crate::schema::Schema;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};

/// What a boundary leaves pending: the writers, each a subject's ownership
/// range, still held behind it, and the outputs of producers that may run.
#[derive(Default)]
pub(in crate::commit) struct Boundary {
    waiting: BTreeSet<RowKey>,
    running: BTreeSet<SchemaAspectId>,
}

impl Boundary {
    /// Whether the writer `writer` of a subject waits for a later boundary.
    pub(super) fn waits(&self, writer: RowKey) -> bool {
        self.waiting.contains(&writer)
    }

    /// Whether some subject of the producer of `output` may still run.
    pub(super) fn runs(&self, output: SchemaAspectId) -> bool {
        self.running.contains(&output)
    }
}

impl Pending {
    /// The boundary `state` reaches once no producer can run.
    pub(in crate::commit) fn boundary(
        &self,
        schema: &Schema,
        state: &DerivedState,
    ) -> Result<Boundary, Error> {
        let mut boundary = Boundary::default();
        for (&(output, _), pool) in &self.pools {
            for (&subject, &rank) in &pool.ranks {
                if state.holds_writer(schema, output, rank)? {
                    boundary.waiting.insert(ownership(subject, output));
                }
            }
        }
        for node in state.unsettled() {
            if let Some((decl, _)) = state.target_of(node) {
                boundary.running.insert(schema.numbered(decl)?.output());
            }
        }
        Ok(boundary)
    }

    /// Whether `boundary` settles any name: a writer's that no longer
    /// waits, or a departing row's whose producer no longer runs.
    pub(in crate::commit) fn settles(&self, boundary: &Boundary) -> bool {
        (self.pools.iter()).any(|(&(output, _), pool)| {
            let mut writers = pool.ranks.keys();
            writers.any(|&subject| !boundary.waits(ownership(subject, output)))
                || !boundary.runs(output) && !pool.departing.is_empty()
        })
    }

    /// Settles every name `boundary` no longer holds back.
    pub(in crate::commit) fn settle(
        &mut self,
        tx: &mut Tx,
        boundary: &Boundary,
    ) -> Result<(), Error> {
        let mut lent = self.lent.iter();
        if lent.any(|(w, _)| !boundary.waits(*w) && !boundary.runs(w.aspect())) {
            return Err(Error::Schema("emitted identity already exists"));
        }
        let mut pools = std::mem::take(&mut self.pools);
        let mut drafted = BTreeSet::new();
        for key in tx.imported.drafted.pools() {
            if preview_sees(tx.previewer.as_ref(), key.1)? {
                pools.entry(key).or_default();
                drafted.insert(key);
            }
        }
        let plans = pools.values().flat_map(|pool| pool.plans.values());
        let live = plans.flat_map(|(rows, _)| rows.values().copied());
        let live: BTreeSet<_> = live.collect();
        for (&key, pool) in &mut pools {
            // A row that returned keeps its name, whatever its plan states.
            pool.part(|id| !live.contains(id));
            let later = pool.defer(key.0, boundary);
            if !later.is_empty() {
                self.pools.insert(key, later);
            }
        }
        // Only a draft's landing settles a pool whose writers all wait.
        pools.retain(|key, pool| !pool.is_empty() || drafted.contains(key));
        let settled = std::mem::take(&mut self.settled);
        for (&key, pool) in &mut pools {
            let landed = pool.carry(tx, key, &settled)?;
            let kept = pool.apply(tx, (key.0, boundary.runs(key.0)), &landed, &settled)?;
            let later = &mut self.pools.entry(key).or_default().departing;
            for (local, holders) in kept {
                later.entry(local).or_default().extend(holders);
            }
        }
        // What still waits is still unnamed, or still stands where it did.
        self.pools.retain(|_, pool| !pool.is_empty());
        let pending: BTreeSet<_> = self.pools.values().flat_map(Pool::rows).collect();
        self.fresh.retain(|id| pending.contains(id));
        let stands = settled.into_iter().filter(|(id, _)| pending.contains(id));
        self.settled = stands.collect();
        Ok(())
    }
}

impl Pool {
    /// Takes out the subjects whose writer of `output` waits at `boundary`.
    fn defer(&mut self, output: SchemaAspectId, boundary: &Boundary) -> Pool {
        let waits = |subject: &EntityId| boundary.waits(ownership(*subject, output));
        let mut later = Pool::default();
        (later.plans, self.plans) = take_where(&mut self.plans, waits);
        (later.ranks, self.ranks) = take_where(&mut self.ranks, waits);
        let mut stay = Departing::new();
        for (local, mut holders) in std::mem::take(&mut self.departing) {
            let (left, stays) = take_where(&mut holders, waits);
            for (part, holders) in [(&mut later.departing, left), (&mut stay, stays)] {
                if !holders.is_empty() {
                    part.insert(local.clone(), holders);
                }
            }
        }
        self.departing = stay;
        later
    }

    pub(super) fn is_empty(&self) -> bool {
        self.plans.is_empty() && self.departing.is_empty()
    }

    /// Every row the pool holds or saw depart.
    pub(super) fn rows(&self) -> impl Iterator<Item = EntityId> + '_ {
        let planned = self.plans.values().flat_map(|(rows, _)| rows.values());
        let departing = self.departing.values().flat_map(BTreeMap::values);
        planned.chain(departing).copied()
    }
}

/// Splits `map` into the entries whose key `pick` accepts and the rest.
fn take_where<V>(
    map: &mut BTreeMap<EntityId, V>,
    pick: impl Fn(&EntityId) -> bool,
) -> (BTreeMap<EntityId, V>, BTreeMap<EntityId, V>) {
    std::mem::take(map)
        .into_iter()
        .partition(|(id, _)| pick(id))
}
